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

/// The game globals the step reads, from the entry's `player` part; `None`
/// when the entry holds none.
pub fn globals(read: &Read) -> Option<Globals> {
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
        // Multiplayer plays on normal (1); the host reads no campaign
        // difficulty for a Halo 1 biped.
        difficulty: 1,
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
/// `read`, with the host's words `frame`, over `world`: the step with the
/// ported physics in front of `stages`. A player's biped whose entry holds
/// no player information is [`NO_PLAYER_INFORMATION`].
pub fn step_object(
    object: &mut H1Object,
    read: &Read,
    frame: &mut Frame,
    stages: &mut dyn Stages,
    world: &mut dyn World,
) -> Step {
    if !matches!(object.body, Body::Biped(_)) {
        return Step::Unported(biped::NO_FRAME);
    }
    let globals = match globals(read) {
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

    #[test]
    fn the_live_animation_answers_the_jump_request() {
        let mut b = Biped { frame: Frame { control_flags: control::JUMP, ..Frame::default() }, state: BipedState::default() };
        assert_eq!(Live::default().animation(&mut b, &[0, 0]), Ok(true));
        b.frame.control_flags = 0;
        assert_eq!(Live::default().animation(&mut b, &[0, 0]), Ok(false));
    }
}
