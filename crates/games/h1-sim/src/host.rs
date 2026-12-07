//! The Halo 1 biped step on a live host (docs/games/h1/physics.md, "Biped
//! step", "Control input"): the [`Frame`] filled from the host's
//! [`Motion`], the [`Globals`] from the entry's `player` part, the step run
//! with the ported stages ([`crate::biped::Walk`] in front of [`Live`]), and
//! what it left written back. The registered step ([`crate::seam`]) calls
//! [`step_object`] inside the structure the host lends.
//!
//! | Frame | From the motion |
//! |---|---|
//! | position, forward, up | as they are |
//! | velocity | times a tick: the host's is a second's, Halo 1's a tick's |
//! | throttle, desired facing, aim | the control record's throttle, desired facing and desired aim |
//! | control flags | bit 0 the crouch request, bit 1 the jump request (the unit control's order) |
//! | crouch, stun | as they are |
//! | player, its speed | 0 for a player's biped, -1 for none; the player's speed factor |
//! | root motion | the playing animation's root motion (forward, left, up a frame), no yaw |
//! | the rest | [`Frame::default`]: no actor, not limp, no parent (the host's seat update places a seated biped) |
//!
//! Written back when the step ran: the position (the step moved the biped
//! through the structure: [`Motion::placed`]), the velocity (a second's
//! again), forward, up, the crouch, and the ground normal (none while
//! airborne).

use h1_contract::physics::entry::Read;
use sim_objects::steps::Motion;

use crate::Step;
use crate::biped::{self, Biped, Definition, Frame, Globals, PlayerInformation, Requests, Root, Stages};
use crate::state::{BipedState, Body, H1Object};
use crate::world::World;

/// The host's tick: its velocity is per second, Halo 1's per tick.
pub const TICK: f32 = 1.0 / 30.0;

/// The unit control flag bits the frame carries (`+0x1b8`): the crouch
/// and jump requests.
pub mod control {
    pub const CROUCH: u32 = 1 << 0;
    pub const JUMP: u32 = 1 << 1;
}

/// The entry of a player's biped holds no `player` part: an entry written
/// before the converter kept the `matg` player information.
pub const NO_PLAYER_INFORMATION: &str = "the Halo 1 biped's h1mv entry holds no matg player information; `h2 import halo1` writes it (docs/games/h1/physics.md, \"Data kept from Halo 1\")";

/// The [`Frame`] of a biped whose host motion is `m`.
pub fn frame(m: &Motion) -> Frame {
    let control_flags = if m.crouch_held { control::CROUCH } else { 0 } | if m.jump_held { control::JUMP } else { 0 };
    Frame {
        position: m.position,
        velocity: m.velocity.map(|v| v * TICK),
        forward: m.forward,
        up: m.up,
        desired_facing: m.desired_facing,
        throttle: m.throttle,
        aim: m.desired_aim,
        control_flags,
        crouch: m.crouch,
        stun: m.stun,
        player: if m.player { 0 } else { u32::MAX },
        player_speed: if m.player { m.full_speed } else { 1.0 },
        root: Some(Root { motion: m.root_motion, yaw: 0.0 }),
        game_time: m.tick,
        ..Frame::default()
    }
}

/// The game globals the step reads, from the entry's `player` part and the
/// game's `difficulty` the host read (normal, 1, when it reads none: a
/// multiplayer game's); `None` when the entry holds no `player` part.
pub fn globals(read: &Read, difficulty: Option<i16>) -> Option<Globals> {
    let p = read.player.as_ref()?;
    Some(Globals {
        jump_penalty: p.stun_jumping_penalty,
        super_jump: false,
        player: PlayerInformation {
            walking_speed: p.walking_speed,
            double_speed: p.double_speed,
            run: p.run,
            run_acceleration: p.run_acceleration,
            sneak: p.sneak,
            sneak_acceleration: p.sneak_acceleration,
            airborne_acceleration: p.airborne_acceleration,
            stun_movement_penalty: p.stun_movement_penalty,
        },
        double_speed: false,
        // `[[0x27629c] +0x0e]`: Halo 2's game globals hold the game's
        // difficulty in the same order (0 easy to 3 legendary).
        difficulty: difficulty.unwrap_or(1),
        // Row 8 of `matg`'s difficulty table, which `0xfaed0` reads.
        speed_variance: p.speed_variance,
        falling: p.falling.map(|f| biped::Falling { terminal: f.terminal, harmful: f.harmful }),
        // The cheat bytes `0x2fab51` and `0x2fab53` are clear in a game:
        // players take falling damage and bumping possesses nothing.
        no_player_falling_damage: false,
        bump_possession: false,
        ..Globals::default()
    })
}

/// The motion `m` with what the step left in `f` and `state`.
pub fn motion(f: &Frame, state: &BipedState, m: &Motion) -> Motion {
    let grounded = state.flags & biped::flag::AIRBORNE == 0;
    Motion {
        position: f.position,
        velocity: f.velocity.map(|v| v / TICK),
        forward: f.forward,
        up: f.up,
        crouch: f.crouch,
        ground_normal: grounded.then_some(state.normal),
        placed: true,
        ..*m
    }
}

/// The host's own stages for a live biped: the ported stages run in
/// [`crate::biped::Walk`], so these are the parts no Halo 1 routine holds.
///
/// | Stage | Answer |
/// |---|---|
/// | `animation` (`0x41b40`) | 1 on a tick the jump is requested. Halo 1's update answers 1 (`0x41d75`) when the unit's animation byte `+0x253` is `0x27` (the byte table at `0x420a0`, case 4 of the jumps at `0x42088`) and the base animation's advance (`0xa3130`) answers 2, its key frame passed; the host plays the converted animation and keeps no Halo 1 animation frame, so the launch is taken on the request's tick (the key frame's delay is not kept) |
/// | `jump_effect` | kept for the host's effects (the converted animation's own effect plays) |
/// | `actor_jump` | no actor: a live Halo 1 biped has none (the AI is the host's) |
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// The contact points a jump launched from this tick.
    pub effects: Vec<u16>,
    /// What the after stages and the seat branch asked of the host's own
    /// systems this tick, in order, for the host to carry out.
    pub actions: Vec<Action>,
}

/// A host system the biped step asks for ([`crate::biped::Stages`]).
/// The seam hands the host the ones its systems carry out
/// ([`Action::request`]); the AI's and the ragdoll's are asked only of an
/// actor's or a limp biped, which a live frame never is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// `0x4af60`: `effect` at contact point `contact`.
    Effect { effect: u16, contact: u16 },
    /// `0x4dec0`: the ragdoll pass.
    Ragdoll,
    /// `0x43af0`: the melee strike.
    MeleeStrike,
    /// `0x49321` on: the AI's fall probe for the actor.
    ActorFall(u32),
    /// `0x8dc60`: remove the biped.
    Remove,
    /// `0x4b620` on: the actor's call-out about its vehicle.
    VehicleCallout(u32),
    /// `0x428f0`: leave the seat.
    ExitSeat,
    /// `0x425d0`: thrown out of the seat.
    Eject,
    /// `0x95680` with the falling damage effect at `scale` (`0x4b93e`).
    FallingDamage(f32),
    /// `0x94280`, `0x95680` with the distance damage effect (`0x4b97c`).
    TerminalDamage,
}

impl Stages for Live {
    fn seated(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Ok(())
    }
    fn physics(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests, _: &mut dyn World) -> Result<(), &'static str> {
        Ok(())
    }
    fn after(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Ok(())
    }
    fn animation(&mut self, b: &mut Biped, _: &Requests) -> Result<bool, &'static str> {
        Ok(b.frame.control_flags & control::JUMP != 0)
    }
    fn actor_jump(&mut self, _: u32, _: f32, _: bool, _: &mut [f32; 3]) {}
    fn jump_effect(&mut self, contact: u16) {
        self.effects.push(contact);
        // `0x4af60` with effect 4 at each foot.
        self.actions.push(Action::Effect { effect: 4, contact });
    }
    fn contact_effect(&mut self, effect: u16, contact: u16) {
        self.actions.push(Action::Effect { effect, contact });
    }
    fn ragdoll(&mut self, _: &Biped) {
        self.actions.push(Action::Ragdoll);
    }
    fn melee_start(&mut self, _: &Biped) -> Option<[u8; 2]> {
        // The host's melee runs on Halo 2's weapon: no Halo 1 timer starts.
        None
    }
    fn melee_strike(&mut self, _: &Biped) {
        self.actions.push(Action::MeleeStrike);
    }
    fn actor_fall(&mut self, _: &Biped, actor: u32) {
        self.actions.push(Action::ActorFall(actor));
    }
    fn remove(&mut self, _: &Biped) {
        self.actions.push(Action::Remove);
    }
    fn vehicle_callout(&mut self, _: &Biped, actor: u32) {
        self.actions.push(Action::VehicleCallout(actor));
    }
    fn exit_seat(&mut self, _: &Biped) {
        self.actions.push(Action::ExitSeat);
    }
    fn eject(&mut self, _: &Biped) {
        self.actions.push(Action::Eject);
    }
    fn falling_damage(&mut self, _: &Biped, scale: f32) {
        self.actions.push(Action::FallingDamage(scale));
    }
    fn terminal_damage(&mut self, _: &Biped) {
        self.actions.push(Action::TerminalDamage);
    }
}

impl Action {
    /// The engine's request for the action, `None` for the ones a live
    /// frame never asks (an actor's, a limp biped's).
    pub fn request(self) -> Option<sim_objects::steps::Request> {
        use sim_objects::steps::Request;
        match self {
            Action::Effect { effect, contact } => Some(Request::ContactEffect { effect, contact }),
            Action::MeleeStrike => Some(Request::MeleeStrike),
            Action::Remove => Some(Request::Remove),
            Action::ExitSeat => Some(Request::ExitSeat),
            Action::Eject => Some(Request::Eject),
            Action::FallingDamage(scale) => Some(Request::FallingDamage { scale }),
            Action::TerminalDamage => Some(Request::TerminalDamage),
            Action::Ragdoll | Action::ActorFall(_) | Action::VehicleCallout(_) => None,
        }
    }
}

/// One tick of the biped `object` (taken out of the store), whose entry is
/// `read`, with the host's words `frame` and the game's `difficulty`, over
/// `world`: the step with the ported physics in front of `stages`. A
/// player's biped whose entry holds no player information is
/// [`NO_PLAYER_INFORMATION`].
pub fn step_object(
    object: &mut H1Object,
    read: &Read,
    frame: &mut Frame,
    difficulty: Option<i16>,
    stages: &mut dyn Stages,
    world: &mut dyn World,
) -> Step {
    if !matches!(object.body, Body::Biped(_)) {
        return Step::Unported(biped::NO_FRAME);
    }
    let globals = match globals(read, difficulty) {
        Some(g) => g,
        None if frame.player != u32::MAX => return Step::Unported(NO_PLAYER_INFORMATION),
        None => Globals::default(),
    };
    let Some(tag) = biped::drive::Tag::of(read) else {
        return Step::Unported(biped::drive::NO_TAG);
    };
    let mut walk = biped::Walk { tag, globals, handle: object.handle, host: stages };
    biped::step(object, read, frame, &globals, &mut walk, world)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_takes_a_ticks_velocity_and_gives_back_a_seconds() {
        let m = Motion {
            position: [1.0, 2.0, 3.0],
            velocity: [3.0, 0.0, -1.5],
            throttle: [1.0, 0.0, 0.0],
            desired_facing: [0.0, 1.0, 0.0],
            crouch: 0.5,
            player: true,
            jump_held: true,
            ..Motion::default()
        };
        let mut f = frame(&m);
        assert_eq!(f.position, [1.0, 2.0, 3.0]);
        assert_eq!(f.velocity, [3.0 * TICK, 0.0, -1.5 * TICK]);
        assert_eq!((f.throttle, f.desired_facing, f.crouch, f.player), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.5, 0));
        assert_eq!(f.control_flags, control::JUMP);
        f.forward = [0.0, 1.0, 0.0];
        f.velocity = [0.1, 0.0, 0.0];
        f.position = [1.0, 2.0, 4.0];
        let state = BipedState::default();
        let back = motion(&f, &state, &m);
        assert_eq!(back.forward, [0.0, 1.0, 0.0]);
        assert!((back.velocity[0] - 3.0).abs() < 1e-6);
        assert_eq!(back.position, [1.0, 2.0, 4.0]);
        assert!(back.placed);
        assert_eq!(back.ground_normal, Some([0.0, 0.0, 1.0]));
        let airborne = BipedState { flags: biped::flag::AIRBORNE, ..state };
        assert_eq!(motion(&f, &airborne, &m).ground_normal, None);
    }

    #[test]
    fn the_hosts_actions_become_the_engines_requests_and_an_actors_none() {
        use sim_objects::steps::Request;
        let mut live = Live::default();
        live.jump_effect(2);
        assert_eq!(live.actions, vec![Action::Effect { effect: 4, contact: 2 }]);
        assert_eq!(Action::Effect { effect: 4, contact: 2 }.request(), Some(Request::ContactEffect { effect: 4, contact: 2 }));
        assert_eq!(Action::Remove.request(), Some(Request::Remove));
        assert_eq!(Action::ActorFall(7).request(), None);
        let b = Biped { frame: Frame::default(), state: BipedState::default() };
        live.falling_damage(&b, 0.25);
        live.terminal_damage(&b);
        let asked: Vec<_> = live.actions.drain(1..).filter_map(Action::request).collect();
        assert_eq!(asked, vec![Request::FallingDamage { scale: 0.25 }, Request::TerminalDamage]);
        assert_eq!(frame(&Motion { tick: 90, ..Motion::default() }).game_time, 90);
    }

    /// The multiplayer cyborg's words (`characters\cyborg_mp\cyborg_mp`
    /// and `globals\globals` of a Halo 1 map): player physics, a jump of
    /// 0.07 a tick, a 0.7 tall pill 0.2 wide.
    fn cyborg() -> (biped::Definition, biped::drive::Tag, Globals) {
        let def = biped::Definition {
            flags: 0x202,
            unit_flags: 0x8008,
            moving_turning_speed: 5.893_977,
            stationary_turning: 0.5,
            jump_velocity: 0.07,
            flight: [0.0; 4],
            angular_maximum: [0.0; 2],
        };
        let tag = biped::drive::Tag {
            maximum_velocity: 0.0,
            sidestep_velocity: 0.0,
            acceleration: 0.0,
            deceleration: 0.0,
            crouch_velocity: 0.0,
            slope: [0.707_106_77, -0.342_020_14, -0.707_106_77, 1.25, 0.342_020_14, 0.707_106_77, 0.65],
            collision: [0.7, 0.5, 0.2],
            crouch_transition: 0.166_666_67,
            hurt: 0.0,
            landing: [0.6, 1.0, 1.5, 5.0, 8.0],
        };
        let globals = Globals {
            jump_penalty: 0.8,
            player: PlayerInformation {
                walking_speed: 0.512,
                double_speed: 1.25,
                run: [2.25, 2.0, 2.0],
                run_acceleration: 0.32,
                sneak: [0.9, 0.65, 0.6],
                sneak_acceleration: 0.16,
                airborne_acceleration: 0.035,
                stun_movement_penalty: 0.8,
            },
            difficulty: 1,
            ..Globals::default()
        };
        (def, tag, globals)
    }

    /// A player's biped standing at the origin, facing +x.
    fn player() -> Motion {
        Motion { player: true, full_speed: 1.0, forward: [1.0, 0.0, 0.0], desired_facing: [1.0, 0.0, 0.0], desired_aim: [1.0, 0.0, 0.0], ..Motion::default() }
    }

    /// One tick as the seam runs it: the host's motion into the frame, the
    /// ported step over `world`, the motion written back (the velocity a
    /// second's both ways, as the host keeps it).
    fn tick(m: &mut Motion, state: &mut BipedState, world: &mut dyn World) {
        let (def, tag, globals) = cyborg();
        let mut live = Live::default();
        let mut walk = biped::Walk { tag, globals, handle: 7, host: &mut live };
        let mut b = Biped { frame: frame(m), state: *state };
        state.kept.load(&mut b.frame);
        biped::update(&mut b, &def, &globals, &mut walk, world).expect("the step runs");
        b.state.kept = crate::state::Kept::keep(&b.frame);
        *state = b.state;
        *m = motion(&b.frame, state, m);
    }

    #[test]
    fn a_jump_on_the_ground_rises_to_halo_1s_apex_and_falls_back() {
        // Live: the cyborg rose 0.164 a tick for good (z 67 three seconds
        // on): the host kept handing the step a velocity Halo 2's physics
        // component held, not the one the step left.
        let mut world = crate::world::Plane::ground(0.0);
        let mut state = BipedState::default();
        let mut m = Motion { jump_held: true, ..player() };
        tick(&mut m, &mut state, &mut world);
        assert!((m.velocity[2] - 0.07 / TICK).abs() < 1e-3, "launched at 0.07 a tick: {:?}", m.velocity);
        assert_eq!(m.ground_normal, None, "airborne after the launch");
        m.jump_held = false;
        let (mut top, mut landed) = (0.0f32, None);
        for t in 1..120 {
            tick(&mut m, &mut state, &mut world);
            top = top.max(m.position[2]);
            if landed.is_none() && m.ground_normal.is_some() {
                landed = Some(t);
            }
        }
        // v^2 / 2g high (0.687), the ticks' sum short of the curve by about
        // half a tick's rise; 2 v / g ticks in the air (39).
        let height = 0.07 * 0.07 / (2.0 * crate::physics::GRAVITY);
        assert!((top - height).abs() < 0.06, "{top} high, {height} expected");
        let flight = 2.0 * 0.07 / crate::physics::GRAVITY;
        let landed = landed.expect("the jump comes down");
        assert!((landed as f32 - flight).abs() <= 3.0, "landed on tick {landed}, {flight} expected");
        assert!(m.position[2].abs() < 0.01, "back on the ground: {:?}", m.position);
        assert!(m.velocity[2].abs() < 0.5, "at rest on it: {:?}", m.velocity);
    }

    #[test]
    fn full_stick_reaches_halo_1s_run_speed_in_world_units_a_second() {
        // Live: 0.324 a second, the run acceleration (0.32 a second a
        // tick) taken from rest every tick. Halo 1's cyborg runs at the
        // globals' 2.25 a second, reached in 7 ticks.
        let mut world = crate::world::Plane::ground(0.0);
        let mut state = BipedState::default();
        let mut m = Motion { throttle: [1.0, 0.0, 0.0], ..player() };
        for _ in 0..30 {
            tick(&mut m, &mut state, &mut world);
        }
        let from = m.position;
        for _ in 0..30 {
            tick(&mut m, &mut state, &mut world);
        }
        let speed = m.velocity[0].hypot(m.velocity[1]);
        assert!((speed - 2.25).abs() < 0.03, "{speed} world units a second: {:?}", m.velocity);
        let ran = (m.position[0] - from[0]).hypot(m.position[1] - from[1]);
        assert!((ran - 2.25).abs() < 0.05, "{ran} in a second");
        assert!(m.position[2].abs() < 0.01 && m.ground_normal.is_some(), "on the ground: {:?}", m.position);
    }

    #[test]
    fn a_biped_standing_still_stays_where_it_stands() {
        // Live: z 1.706 to 2.712 standing, at the component's constant
        // [0, 0, 0.072].
        let mut world = crate::world::Plane::ground(0.0);
        let mut state = BipedState::default();
        let mut m = player();
        for _ in 0..90 {
            tick(&mut m, &mut state, &mut world);
        }
        assert!(m.position.iter().all(|c| c.abs() < 0.01), "{:?}", m.position);
        assert!(m.velocity.iter().all(|c| c.abs() < 0.3), "{:?}", m.velocity);
        assert!(m.ground_normal.is_some());
    }

    #[test]
    fn the_live_animation_answers_the_jump_request() {
        let mut b = Biped { frame: Frame { control_flags: control::JUMP, ..Frame::default() }, state: BipedState::default() };
        assert_eq!(Live::default().animation(&mut b, &[0, 0]), Ok(true));
        b.frame.control_flags = 0;
        assert_eq!(Live::default().animation(&mut b, &[0, 0]), Ok(false));
    }
}
