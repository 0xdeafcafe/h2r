//! The Clankers' controller mechanics for a caller that supplies the
//! desired motion. A route has no combat decisions or idle fidgets.

use input::host::HostPadState;

use super::look::{Hand, angle_error};
use super::pad::{Buttons, Feet};
use super::{
    CROUCH, ESCORT_RANGE, Follower, Goal, JUMP, MapData, Mind, Perception, Skill, Vec3, angles,
    dist_xy, movement_stick, objective, reached,
};

impl Mind {
    /// Use the same mesh, obstacle checks, traversal and recovery as a
    /// Clanker walking to an objective. Only movement can request input.
    pub(crate) fn navigate_order(
        &mut self,
        p: &Perception,
        map: Option<&MapData>,
        route: &mut RoutePad,
    ) -> HostPadState {
        let Some(me) = p.me else {
            self.release(p.tick);
            *route = RoutePad::default();
            return HostPadState::default();
        };
        if self.tick.is_some_and(|t| !reached(p.tick, t)) {
            self.release(p.tick);
            *route = RoutePad::default();
        }
        self.tick = Some(p.tick);
        self.slot = p.observations.player.map(|(slot, _)| slot);
        self.work = crate::tuning::current().unwrap_or_default().work;
        self.gave_up = false;
        self.navigated = false;
        let goal = self.decisions.ordered_goal(p);
        let precise = matches!(goal, Some(Goal::Go(_)));
        let destination = match goal {
            Some(Goal::Go(to)) => Some((to, 0.0)),
            Some(Goal::Hold(to, radius)) => Some((to, radius)),
            Some(Goal::Escort(to)) => Some((to, ESCORT_RANGE)),
            _ => None,
        };
        self.doing = match (goal, destination) {
            (Some(goal), Some(_)) => super::Doing::Play(goal),
            _ => super::Doing::Idle,
        };
        // A lift or jump owns the stick through landing, even if the
        // order changes while the bot is in flight.
        let committed = self
            .follower
            .as_ref()
            .filter(|f| f.committed())
            .and_then(Follower::goal);
        let to = committed.or_else(|| {
            let (to, radius) = destination?;
            (precise
                || dist_xy(me.position, to) > radius.max(crate::nav::REACHED)
                || (me.position[2] - to[2]).abs() > radius.max(objective::TAKE_HEIGHT))
            .then_some(to)
        });
        let Some(to) = to else {
            self.invalidate_routes();
            self.stuck.reset();
            *route = RoutePad::default();
            return HostPadState::default();
        };
        let mut bodies = std::mem::take(&mut self.body_scratch);
        bodies.extend(p.others.iter().map(|o| o.position));
        let mut pad = HostPadState::default();
        let walk = if precise {
            self.go_until::<true>(me.position, to, p.tick, map, &mut pad, &bodies)
        } else {
            self.go(me.position, to, p.tick, map, &mut pad, &bodies)
        };
        bodies.clear();
        self.body_scratch = bodies;
        let motion = RouteMotion {
            dir: walk.map_or([0.0; 2], |w| w.walk),
            speed: 1.0,
            yaw: walk
                .filter(|w| w.face != [0.0; 2])
                .map(|w| w.face[1].atan2(w.face[0])),
            jump: pad.buttons.contains(JUMP),
            crouch: pad.buttons.contains(CROUCH),
        };
        route.report(me.aim, p.tick, motion)
    }
}

/// One tick's requested travel and look. The yaw is in world radians.
#[derive(Clone, Copy, Debug, Default)]
pub struct RouteMotion {
    pub dir: [f32; 2],
    pub speed: f32,
    pub yaw: Option<f32>,
    pub jump: bool,
    pub crouch: bool,
}

/// Stateful bot thumb and jump timing for a route's controller.
#[derive(Clone, Debug)]
pub struct RoutePad {
    hand: Hand,
    feet: Feet,
    buttons: Buttons,
}

impl Default for RoutePad {
    fn default() -> Self {
        Self {
            hand: Hand::new(0),
            feet: Feet::new(0),
            buttons: Buttons::new(0),
        }
    }
}

impl RoutePad {
    /// Convert world motion to an ordinary pad in the current view frame.
    /// The caller samples this once per game tick.
    pub fn report(&mut self, aim: Vec3, tick: u32, motion: RouteMotion) -> HostPadState {
        let facing = angles(aim);
        let look = motion.yaw.map(|yaw| angle_error(facing, (yaw, facing.1)));
        self.pad(facing, look, tick, motion)
    }

    fn pad(
        &mut self,
        facing: (f32, f32),
        look: Option<[f32; 2]>,
        tick: u32,
        motion: RouteMotion,
    ) -> HostPadState {
        let jump = self.buttons.jump(motion.jump, tick);
        let desired = (motion.speed > 0.0).then_some(motion.dir);
        // Follow the checked steering direction on turns, without
        // smoothing across the edge of the walkable corridor.
        let walk = self.feet.step(desired, 1, motion.speed, 0.0, jump, |_| false);
        let mut pad = HostPadState {
            left_stick: movement_stick(walk, facing.0),
            right_stick: self.hand.steer(Skill::Legendary, look, 1),
            ..Default::default()
        };
        pad.buttons.set(JUMP, jump);
        pad.buttons.set(CROUCH, motion.crouch);
        pad
    }

    /// [`RoutePad::report`], looking from `eye` at `point` (yaw and
    /// pitch, over the motion's yaw) and pulling the trigger once the aim
    /// is within [`SHOOT_CONE`] of it: a route breaking glass
    /// (`bounce_route`'s break step).
    pub fn report_shooting(
        &mut self,
        aim: Vec3,
        eye: Vec3,
        point: Vec3,
        tick: u32,
        motion: RouteMotion,
    ) -> HostPadState {
        let facing = angles(aim);
        let to = angles([point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]]);
        let error = angle_error(facing, to);
        let mut pad = self.pad(facing, Some(error), tick, motion);
        let on = error[0].abs() <= SHOOT_CONE && error[1].abs() <= SHOOT_CONE;
        pad.right_trigger = if on { 1.0 } else { 0.0 };
        pad
    }
}

/// A route shoots at its point only while the aim is this near it, in yaw
/// and in pitch (radians: 4 degrees).
pub const SHOOT_CONE: f32 = 4.0 * std::f32::consts::PI / 180.0;
