//! The movement seam (docs/dev/multi-game.md, "Seams"): the step
//! `sim-objects` dispatches to under the `halo1` movement key. It claims a
//! biped by the definition's format (a converted Halo 1 tag,
//! `TagFormat::Halo1`) and a vehicle by the `h1mv` entry its definition
//! names, native or made by the level build, whatever its format.
//! The composition root calls [`register`] once at startup: it registers
//! the step and the world's `H1` store ([`H1Store`]), which the process
//! holds for the hosts and the world saves as its `H1` section.
//!
//! A vehicle's tick through the host ([`StepHost`]):
//!
//! | Step | Host call | Here |
//! |---|---|---|
//! | the store | [`StepHost::store`] | the `H1` store; an object it meets first is read from the tags ([`StepHost::with_tags`]) by its definition's mark |
//! | the body | [`StepHost::body`], [`StepHost::control`] | the rigid body and the driver's control |
//! | reconcile | | [`reconcile::reconcile`] |
//! | the step | [`StepHost::with_structure`] | [`crate::vehicle::step`] over [`Structure`] |
//! | the markers | [`StepHost::markers`] | the `hover thrusters` markers (and a plane's `jet thrusters`), for a definition that names a thruster effect ([`crate::vehicle::thrusters`]) |
//! | the hand-off | [`StepHost::set_body`] | [`reconcile::hand_off`] |
//! | the events | [`StepHost::event`] | each sound, damage, effect, blur change and animation update the step hands back, in order |
//! | the outputs | | the function export ([`crate::vehicle::export`]) and the suspension, travel and blur, published by handle ([`crate::outputs`]) |
//! | the structure's gaps | [`StepHost::note_gap`] | a structure query that could not read |
//!
//! A biped's tick is the same shape: the store and its entry, the host's
//! motion ([`StepHost::motion`]) as the step's frame, the step
//! ([`crate::host::step_object`]) over the lent structure, and the motion
//! written back ([`StepHost::set_motion`], placed where the step's move
//! left it). The step turns the biped itself ([`MovementStep::owns_facing`]).
//!
//! Every refusal is a named gap ([`Step::Unported`]) and Halo 2's update
//! carries the object that tick.

use std::sync::Arc;

use h1_contract::physics::entry::Read;
use h1_contract::physics::h2_materials;
use sim_collision::{Bail, Fault, GuestRead};
use sim_objects::movement::{Kind, MovementModel};
use sim_objects::steps::{self, Marker, MovementStep, MovementSteps, Step, StepHost, StructureView};
use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

use crate::features::Error;
use crate::lookup::{self, LookupError};
use crate::outputs::{self, Outputs};
use crate::reconcile;
use crate::state::{Body, H1Object, vehicle_flag};
use crate::store::{self, run};
use crate::structure::Structure;
use crate::vehicle::{Control, Input, Outcome, export};
use crate::world::World;
use crate::{H1Store, biped};

/// The host holds no `H1` store: the composition root did not register it.
pub const NO_STORE: &str =
    "the host holds no H1 store (h1_sim::register registers it; docs/games/h1/physics.md, \"Havok interplay\")";
/// The host names no definition for the object.
pub const NO_DEFINITION: &str = "the host names no definition for the Halo 1 object (docs/games/h1/physics.md, \"Which objects\")";
/// The host lends no tags to read the object's entry from.
pub const NO_TAGS: &str = "the host lends no tags to read the Halo 1 entry from (VehicleHost::step_tags; docs/games/h1/physics.md, \"Which objects\")";
/// The definition carries no `h1mv` mark, or its entry does not read.
pub const NO_ENTRY: &str =
    "the Halo 1 definition's h1mv entry does not read (docs/games/h1/physics.md, \"Which objects\")";
/// The host reads no body for the object.
pub const NO_BODY: &str = "the host reads no body for the Halo 1 object (docs/games/h1/physics.md, \"Havok interplay\")";
/// The host lends no structure for the step's queries.
pub const NO_STRUCTURE: &str = "the host lends no structure for the Halo 1 step (VehicleHost::step_structure; docs/games/h1/physics.md, \"What's left\")";
/// The host reads no motion for the biped.
pub const NO_MOTION: &str = "the host reads no motion for the Halo 1 biped (docs/games/h1/physics.md, \"Biped step\")";
/// A structure query could not read the collision data.
pub const STRUCTURE_READ: &str =
    "a Halo 1 structure query could not read the collision data (docs/games/h1/physics.md, \"Collision queries\")";

fn structure_gap(e: Error) -> &'static str {
    match e {
        Error::Gap(why) => why,
        Error::Collision(bail) => match bail {
            Bail::Fault => STRUCTURE_READ,
            Bail::Float => "a Halo 1 structure query could not evaluate a floating-point operand",
            Bail::Data => "a Halo 1 structure query encountered unsupported collision data",
            Bail::Depth => "a Halo 1 structure query exceeded the BSP walk limit",
            Bail::Env => "a Halo 1 structure query encountered an unsupported floating-point environment",
            Bail::Budget => "a Halo 1 structure query exceeded the collision cache budget",
            Bail::Alias => "a Halo 1 structure query encountered overlapping guest records",
            Bail::Trap => "a Halo 1 structure query requires traced guest memory accesses",
            Bail::Grow => "a Halo 1 structure query requires guest array growth",
            Bail::Narrow => "a Halo 1 structure query met an id too wide for its guest field",
        },
    }
}

#[test]
fn structure_query_gaps_distinguish_read_faults_from_rejected_operations() {
    assert_eq!(structure_gap(Error::Gap("material")), "material");
    for reason in Bail::ALL {
        let why = structure_gap(Error::Collision(reason));
        assert_eq!(why == STRUCTURE_READ, reason == Bail::Fault);
    }
    assert_ne!(structure_gap(Bail::Float.into()), structure_gap(Bail::Data.into()));
}

/// Halo 1's movement: the vehicle step (`0x39450`) and the biped step
/// (`0x4c980`) of a definition that names an `h1mv` entry.
pub struct Halo1Movement;

impl MovementStep for Halo1Movement {
    fn model(&self) -> MovementModel {
        MovementModel::Halo1
    }

    fn requires_records(&self) -> bool { true }

    fn player_record(&self, tags: &dyn TagBytes, datum: u32) -> bool {
        crate::lookup::player_record(tags, datum)
    }

    fn suspend_biped(&self, object: u32) {
        steps::with_store(store::KIND, |s| {
            if let Some(store) = s.as_any_mut().and_then(|s| s.downcast_mut::<H1Store>()) {
                store.remove(object);
            }
        });
    }

    fn serves(&self, _: Kind) -> bool {
        true
    }

    /// A biped's Halo 1 data is its format's (the actor rule covers the
    /// rest, docs/games/h1/physics.md, "Which objects").
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }

    /// A vehicle carries Halo 1's data when its definition names a
    /// readable `h1mv` entry: a converted one's, or one the level build
    /// made for a Halo 2 or Halo 3 vehicle (`vehicle.drive`), whatever the
    /// definition's format.
    fn claims_vehicle(&self, definition: u32, host: &mut dyn StepHost) -> bool {
        if h1(host).is_some_and(|s| s.knows(definition)) {
            return true;
        }
        let mut found = None;
        host.with_tags(&mut |tags: &dyn TagBytes| {
            found = entry_from(tags, definition).ok();
        });
        let Some((datum, read)) = found else {
            return false;
        };
        if let Some(store) = h1(host) {
            store.remember(definition, datum, read);
        }
        true
    }

    /// A converted Halo 1 vehicle runs Halo 1's step under every gameplay
    /// model until the level build has refit a complete Halo 2 body onto
    /// it (friction points with their wheel phantom spheres, the lift box,
    /// a powered seat: `sim_objects::vehicle_body`); then the gameplay's
    /// game drives it (docs/games/h1/physics.md, "Which objects"). A
    /// turret has no drive and stays here.
    fn pins_vehicles(&self) -> bool {
        true
    }

    fn step(&self, kind: Kind, object: u32, host: &mut dyn StepHost) -> Step {
        let tick = match kind {
            Kind::Biped => biped_tick(object, host),
            Kind::Vehicle => vehicle_tick(object, host),
        };
        match tick {
            Ok(()) => Step::Ran,
            Err(why) => Step::Unported(why),
        }
    }

    /// Halo 1's biped update turns the biped itself (`0x478d0`, `0x48090`).
    fn owns_facing(&self, kind: Kind) -> bool {
        kind == Kind::Biped
    }

    /// The walk finds its own ground in the structure. Its input frame
    /// takes neither the host's pill contacts nor its support velocity.
    fn needs_biped_ground(&self) -> bool {
        false
    }

    /// Halo 1 moves the cyborg, a biped a player drives and a flier by
    /// speeds of its own and any other biped by its root motion
    /// (`biped::drive::moves_by_root_motion`). A biped whose entry the
    /// store cannot bind answers yes: its step names its own gap.
    fn moves_by_root_motion(&self, object: u32, player: bool, host: &mut dyn StepHost) -> bool {
        if bind_object(host, object).is_err() {
            return true;
        }
        let def = h1(host).and_then(|s| s.read_of(object)).and_then(|read| crate::biped::Definition::of(&read));
        def.is_none_or(|d| crate::biped::drive::moves_by_root_motion(&d, player))
    }
}

/// The host's `H1` store.
fn h1(host: &mut dyn StepHost) -> Option<&mut H1Store> {
    host.store(store::KIND)?.as_any_mut()?.downcast_mut::<H1Store>()
}

/// Check the live definition even for a known handle. A cinematic rewind
/// can replay the same handle allocation with a different object.
fn bind_object(host: &mut dyn StepHost, object: u32) -> Result<(), &'static str> {
    let definition = host.definition(object).ok_or(NO_DEFINITION)?;
    if h1(host).ok_or(NO_STORE)?.bind_cached(object, definition) {
        return Ok(());
    }
    let mut found = None;
    let lent = host.with_tags(&mut |tags: &dyn TagBytes| {
        found = entry_from(tags, definition).ok();
    });
    if !lent {
        return Err(NO_TAGS);
    }
    let (datum, read) = found.ok_or(NO_ENTRY)?;
    h1(host).ok_or(NO_STORE)?.bind_definition(object, definition, datum, read);
    Ok(())
}

/// The entry marked by the full definition datum.
fn entry_from(tags: &dyn TagBytes, definition: u32) -> Result<(u32, Read), LookupError> {
    let loc = tags
        .locate(definition as u16)?
        .filter(|l| l.datum == definition)
        .ok_or(LookupError::NoTag { datum: definition })?;
    let datum = lookup::marked(tags, loc.address)?.ok_or(LookupError::NoTag { datum: definition })?;
    let (_, read) = lookup::entry(tags, datum)?;
    Ok((datum, read))
}

/// The structure's memory as a sized reader for [`Structure`].
struct Memory<'a>(&'a dyn GuestRead);

impl GuestRead for Memory<'_> {
    fn memory_revision(&self) -> (u64, u64) {
        self.0.memory_revision()
    }
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        self.0.read(addr, dst)
    }
}

thread_local! {
    /// The Halo 1 types of the last structure's materials, by the view's
    /// generation: mapped once per structure, not once a tick.
    static TYPES: std::cell::RefCell<(u64, Arc<[Option<u16>]>)> =
        std::cell::RefCell::new((0, Arc::from(Vec::new())));
}

/// Each structure material's Halo 1 type (`h2_materials::h1_type` of its
/// global material's name; `None` unnamed or unmapped), kept under the
/// view's generation (0: mapped anew).
pub fn material_types(view: &StructureView<'_>) -> Arc<[Option<u16>]> {
    let map = || -> Arc<[Option<u16>]> {
        view.materials.iter().map(|m| m.as_deref().and_then(h2_materials::h1_type)).collect()
    };
    if view.generation == 0 {
        return map();
    }
    TYPES.with(|t| {
        let mut t = t.borrow_mut();
        if t.0 != view.generation {
            *t = (view.generation, map());
        }
        t.1.clone()
    })
}

/// One tick of the vehicle `object`, or the named gap that stops it.
fn vehicle_tick(object: u32, host: &mut dyn StepHost) -> Result<(), &'static str> {
    // The store, and the entry of an object it meets first.
    bind_object(host, object)?;
    let head = host.body(object).ok_or(NO_BODY)?;
    let control = host.control(object).unwrap_or_default();
    let (mut h1o, read) = h1(host).ok_or(NO_STORE)?.take(object).ok_or(NO_ENTRY)?;
    let flip = host.right_vehicle();
    if (1..=4).contains(&flip) && let Body::Vehicle(state) = &mut h1o.body {
        state.flags |= vehicle_flag::FLIPPING;
        state.flip_kind = flip;
        state.flip_ticks = 0;
    }
    // `0x36d20` looks the markers up only for a definition with a thruster
    // effect.
    let markers = if read.tail.effect { host.markers(object, THRUSTERS).unwrap_or_default() } else { Vec::new() };
    // `0x37080`, the plane's, also asks for its jet thrusters (`0x1f7578`).
    let is_plane = read.vehicle.as_ref().is_some_and(|v| v.kind == h1_contract::physics::vehicle::Type::Plane);
    let jet = if read.tail.effect && is_plane { host.markers(object, JET_THRUSTERS).unwrap_or_default() } else { Vec::new() };

    let mut answer = None;
    let mut errors = Vec::new();
    let lent = host.with_structure(&mut |view: &StructureView<'_>| {
        let materials = material_types(view);
        let memory = Memory(view.memory);
        let mut world =
            Structure::new(view.bsp, &memory, view.structure, view.leaf_clusters, &materials, view.world_bounds);
        world.intact = view.intact;
        world.include_instances(view.generation);
        world.vehicle_limits = view.vehicle_limits;
        answer = Some(tick(&mut h1o, &read, &head, &control, &markers, &jet, &mut world));
        if let Some(e) = world.take_error() {
            errors.push(structure_gap(e));
        }
    });
    // The state goes back whatever the step answered.
    h1(host).ok_or(NO_STORE)?.put(h1o);
    let (tail, placed) = match (lent, answer) {
        (false, _) | (true, None) => return Err(NO_STRUCTURE),
        (true, Some((Outcome::Unported(why), _))) => return Err(why),
        (true, Some((Outcome::Ran(tail), placed))) => (tail, placed),
    };
    for why in errors {
        host.note_gap(why);
    }
    if (1..=4).contains(&flip) { host.righting_started(); }
    for e in &tail.events {
        host.event(object, e);
    }
    if let Some(b) = placed {
        host.set_body(object, &b);
    }
    Ok(())
}

/// One tick of the biped `object`, or the named gap that stops it: the
/// store's state and entry, the host's motion as the [`biped::Frame`], the
/// step ([`crate::host::step_object`]) over the structure the host lends,
/// and the motion it left written back.
fn biped_tick(object: u32, host: &mut dyn StepHost) -> Result<(), &'static str> {
    bind_object(host, object)?;
    let m = host.motion(object).ok_or(NO_MOTION)?;
    let (mut h1o, read) = h1(host).ok_or(NO_STORE)?.take(object).ok_or(NO_ENTRY)?;
    let mut frame = crate::host::frame(&m);
    frame.local_seed = h1(host).ok_or(NO_STORE)?.seed;
    let mut live = crate::host::Live { melee: m.melee, ..crate::host::Live::default() };

    let mut answer = None;
    let mut errors = Vec::new();
    let lent = host.with_structure(&mut |view: &StructureView<'_>| {
        let materials = material_types(view);
        let memory = Memory(view.memory);
        let mut world =
            Structure::new(view.bsp, &memory, view.structure, view.leaf_clusters, &materials, view.world_bounds);
        world.intact = view.intact;
        world.include_instances(view.generation);
        world.vehicle_limits = view.vehicle_limits;
        answer = Some(crate::host::step_object(&mut h1o, &read, &mut frame, m.difficulty, &mut live, &mut world));
        if let Some(e) = world.take_error() {
            errors.push(structure_gap(e));
        }
    });
    let state = match &h1o.body {
        Body::Biped(s) => Some(*s),
        Body::Vehicle(_) => None,
    };
    let store = h1(host).ok_or(NO_STORE)?;
    store.put(h1o);
    if answer == Some(Step::Ran) {
        // The game's local random moved on for every biped.
        store.seed = frame.local_seed;
        store.landing.remove(&object);
        for action in &live.actions {
            match action {
                crate::host::Action::FallingDamage(scale) => { store.landing.insert(object, *scale); }
                crate::host::Action::TerminalDamage => { store.landing.insert(object, -1.0); }
                _ => {}
            }
        }
    }
    match (lent, answer) {
        (false, _) | (true, None) => return Err(NO_STRUCTURE),
        (true, Some(Step::Unported(why))) => return Err(why),
        (true, Some(Step::Ran)) => {}
    }
    for why in errors {
        host.note_gap(why);
    }
    let state = state.ok_or(biped::NO_FRAME)?;
    host.set_motion(object, &crate::host::motion(&frame, &state, &m, live.timing));
    // What the stages asked of the host's own systems, in order.
    for request in live.actions.drain(..).filter_map(crate::host::Action::request) {
        host.request(object, request);
    }
    Ok(())
}

/// The marker name `0x36d20` asks for (`0x1f75a8`).
pub const THRUSTERS: &str = "hover thrusters";
/// The second marker name `0x37080` asks for (`0x1f7578`).
pub const JET_THRUSTERS: &str = "jet thrusters";

/// One tick of the vehicle `h1o`, whose entry is `read`, over `world`:
/// the host's body `head` reconciled with its pose, the step with the
/// driver's `control` and the thrusters' `markers`, the outputs published
/// ([`publish`]), and the body the host is handed (`None` for an attached
/// vehicle or a scripted prop with no `phys`).
pub fn tick(
    h1o: &mut H1Object,
    read: &Read,
    head: &steps::Body,
    control: &steps::Control,
    markers: &[Marker],
    jet: &[Marker],
    world: &mut dyn World,
) -> (Outcome, Option<steps::Body>) {
    let phys = read.phys.as_ref();
    if phys.is_none() {
        // 0x39450 skips the integrator for these. Follow the host's
        // animated seat instead of steering it back to its first pose.
        h1o.pose = Some(reconcile::pose_of(head, None));
    } else if !head.attached {
        let gap = h1o.pose.as_ref().map(|p| reconcile::gap(p, head, phys));
        let did = reconcile::reconcile(&mut h1o.pose, &mut h1o.flags, head, phys);
        reconcile::note(h1o.handle, did, gap);
    } else {
        // The parent places the object every tick. A cached world pose
        // belongs to the old attachment, including on the release tick.
        h1o.pose = Some(reconcile::pose_of(head, phys));
    }
    // Halo 2's hover (`vehicle_hover`, the end of a
    // `recording_play_and_hover`) is Halo 1's plane hold (`+0x424` bit 1,
    // `plane::HELD`): b30's insertion Pelicans stop over the landing zone
    // when their recordings end, rather than fly on with the last throttle.
    if let Body::Vehicle(v) = &mut h1o.body {
        if control.hover {
            v.flags |= crate::vehicle::plane::HELD;
        } else {
            v.flags &= !crate::vehicle::plane::HELD;
        }
    }
    let input = Input {
        control: Control {
            crouch: control.crouch,
            jump: control.jump,
            facing: control.facing,
            throttle: [control.throttle[0], control.throttle[1]],
            // The driver's and gunner's power (object `+0x2e8`, `+0x2ec`):
            // the host's seat power, 0 for an empty seat, so an empty
            // flier or hover vehicle has no lift, thrust or torque and
            // rests on its points as Halo 1's does.
            power: control.power,
            ai: control.ai,
        },
        attached: head.attached,
        markers: markers.to_vec(),
        jet_markers: jet.to_vec(),
    };
    reconcile::note_throttle(h1o.handle, input.control.throttle);
    if let Some(v) = read.vehicle.as_ref() {
        reconcile::note_words(
            h1o.handle,
            [v.maximum_forward_speed, v.maximum_reverse_speed, v.speed_acceleration, v.speed_deceleration],
        );
    }
    let outcome = run(h1o, read, &input, world);
    if let Outcome::Ran(_) = outcome {
        publish(h1o, read);
    }
    let placed = match (&outcome, h1o.pose, head.attached, phys) {
        (Outcome::Ran(_), Some(target), false, Some(_)) => Some(reconcile::hand_off(head, &target, phys)),
        _ => None,
    };
    (outcome, placed)
}

/// Publishes the vehicle `h1o`'s outputs ([`outputs`]): the function
/// inputs its definition's export (`0x35a70`) makes of the tick's state,
/// a slot whose source is 0 keeping what it last held, and its
/// suspension, travel and blur.
pub fn publish(h1o: &H1Object, read: &Read) {
    let (Body::Vehicle(v), Some(pose), Some(words)) = (&h1o.body, h1o.pose.as_ref(), read.vehicle.as_ref()) else {
        return;
    };
    let previous = outputs::read(h1o.handle).map_or([0.0; 4], |o| o.inputs);
    let inputs = export::export(v, pose, h1o.flags, words, previous);
    outputs::publish(
        h1o.handle,
        Outputs { inputs, suspension: v.suspension, travel: v.travel, blur: v.flags & vehicle_flag::BLUR != 0 },
    );
}

/// The agent API's reading of a Halo 1 object (`h1`): its vehicle state.
fn report(store: &dyn std::any::Any, handle: u32) -> Option<Vec<(&'static str, steps::Field)>> {
    use steps::Field::{Float, Int};
    let store = store.downcast_ref::<H1Store>()?;
    let o = store.get(handle)?;
    let mut fields = vec![("entry", Int(i64::from(o.entry))), ("flags", Int(i64::from(o.flags)))];
    if let Body::Vehicle(v) = &o.body {
        let n = reconcile::noted(handle).unwrap_or_default();
        let names = ["suspension_0", "suspension_1", "suspension_2", "suspension_3",
            "suspension_4", "suspension_5", "suspension_6", "suspension_7"];
        fields.extend(names.into_iter().zip(v.suspension).map(|(name, byte)| (name, Int(i64::from(byte)))));
        fields.extend([
            ("speed", Float(f64::from(v.speed))),
            ("slide", Float(f64::from(v.slide))),
            ("turn", Float(f64::from(v.turn))),
            ("vehicle_flags", Int(i64::from(v.flags))),
            ("rest_ticks", Int(i64::from(v.rest_ticks))),
            ("flip_kind", Int(i64::from(v.flip_kind))),
            ("flip_ticks", Int(i64::from(v.flip_ticks))),
            ("reconcile_kept", Int(i64::from(n.kept))),
            ("reconcile_adopted", Int(i64::from(n.adopted))),
            ("reconcile_gap_x", Float(f64::from(n.gap[0]))),
            ("reconcile_gap_y", Float(f64::from(n.gap[1]))),
            ("reconcile_gap_z", Float(f64::from(n.gap[2]))),
            ("rest_points", Int(i64::from(n.rest.points))),
            ("rest_slow", Int(i64::from(n.rest.slow))),
            ("rest_ground", Int(i64::from(n.rest.ground))),
            ("rest_foreign", Int(i64::from(n.rest.foreign))),
            ("rest_hover", Int(i64::from(n.rest.hover))),
            ("rest_v2", Float(f64::from(n.rest.v2))),
            ("rest_w2", Float(f64::from(n.rest.w2))),
            ("speed_max_forward", Float(f64::from(n.speed_words[0]))),
            ("speed_max_reverse", Float(f64::from(n.speed_words[1]))),
            ("speed_acceleration", Float(f64::from(n.speed_words[2]))),
            ("speed_deceleration", Float(f64::from(n.speed_words[3]))),
            ("throttle_forward", Float(f64::from(n.throttle[0]))),
            ("throttle_left", Float(f64::from(n.throttle[1]))),
            ("hover_word", Float(f64::from(v.hover))),
            ("air_ticks", Int(i64::from(v.air_ticks))),
            ("ground_ticks", Int(i64::from(v.ground_ticks))),
        ]);
        // The step's own pose (the centre of mass, velocities a tick): the
        // fall speed a landing meets and the height it settles at.
        if let Some(p) = &o.pose {
            fields.extend([
                ("pose_z", Float(f64::from(p.position[2]))),
                ("pose_vx", Float(f64::from(p.velocity[0]))),
                ("pose_vy", Float(f64::from(p.velocity[1]))),
                ("pose_vz", Float(f64::from(p.velocity[2]))),
                ("pose_up_z", Float(f64::from(p.up[2]))),
            ]);
        }
    }
    if let Body::Biped(b) = &o.body {
        fields.push(("landing_damage", Float(f64::from(store.landing.get(&handle).copied().unwrap_or_default()))));
        fields.push(("biped_flags", Int(i64::from(b.flags))));
    }
    Some(fields)
}

/// The report's name ([`steps::register_report`]).
pub const REPORT: &str = "h1";

/// Registers Halo 1's movement, its `H1` store, its report and its
/// grenade release in the process's registries
/// ([`sim_objects::steps::register`], [`steps::register_store`],
/// [`steps::register_report`],
/// [`sim_objects::grenade_steps::register_launch`]).
pub fn register() {
    steps::register(Arc::new(Halo1Movement));
    sim_objects::weapon_steps::register_release_cancels_repeat(MovementModel::Halo1);
    sim_objects::object_floats::register(Arc::new(crate::floats::Halo1Floats));
    sim_objects::grenade_steps::register_launch(Arc::new(crate::grenade::Halo1Launch));
    register_entries();
    steps::register_store(store::KIND, || Box::new(H1Store::new()));
    steps::register_report(store::KIND, REPORT, report);
}

/// Halo 1's answers with no step of its own (`h1-game`'s manifest): `host`
/// for its grenade slots, weapons, projectiles and machines (Halo 2's
/// update on its converted fields), `off` for hit aftermath, equipment and
/// turret detach. Its gravity scale is registered by [`crate::gravity`].
pub fn register_entries() {
    use sim_objects::bridge::Entry::{Host, Off};
    let h1 = MovementModel::Halo1;
    sim_objects::grenade_steps::register_entry(h1, Host);
    sim_objects::weapon_steps::register_entry(h1, Host);
    sim_objects::projectile_steps::register_entry(h1, Host);
    sim_objects::machine_rules::register_entry(h1, Host);
    sim_objects::damage_steps::register_entry(h1, Off);
    sim_objects::equipment_steps::register_entry(h1, Off);
    sim_objects::detach_rules::register_entry(h1, Off);
}

/// Registers Halo 1's movement in a registry the host holds.
pub fn register_in(steps: &mut MovementSteps) {
    steps.register(Arc::new(Halo1Movement));
}
