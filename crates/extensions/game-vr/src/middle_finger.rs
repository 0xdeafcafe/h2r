//! The middle finger (docs/extensions/game/vr-head-look.md, "The middle
//! finger"): the player flips off the Covenant with the free left hand, and
//! they react.
//!
//! 1. **Detect.** The left Touch controller's grip let go (it sits under
//!    the middle finger), the index finger on the trigger and the thumb on a
//!    face button or the stick, held [`MiddleFinger::hold_s`]
//!    ([`Detector`]). Only with a free left hand: no weapon in it (dual
//!    wield), no two-hand support on the right gun, no hand interaction, a
//!    tracked controller, the player on foot.
//! 2. **Pose.** While it is held the renderer blends the left hand's finger
//!    bones into the cut sprint pose of the SMG
//!    (`native_render::hand_pose::fingers`); the blend is the renderer's,
//!    this only says whether the gesture is held.
//! 3. **React.** When it starts, the Covenant Grunts and Elites within
//!    [`MiddleFinger::range_wu`] world units and [`MiddleFinger::view_deg`]
//!    of where the head faces react ([`select`]) through the retail AI's own
//!    berserk (`ai_berserk`, the guest function `0x275b20` the HaloScript
//!    builtin calls): an Elite charges, and a berserking actor is scary to
//!    the Grunts around it (`matg` `berserking_actor_scariness`), which is
//!    what makes them panic. A Grunt itself is berserked too (retail's
//!    panic).
//!
//! Only a solo campaign takes the reaction: it changes actors' state, so in
//! co-op, a lockstep or networked session and a film it is not made (the
//! pose still shows; it is the renderer's alone). The detector reads the
//! headset's controller state as it arrived, not the admitted inputs
//! (`input_hands::hand_admit`), which carry no analog or touch values: nothing in
//! a session that must agree depends on it.

use vr_tuning::MiddleFinger;

type V = [f32; 3];

/// The feature's name (`H2_FEATURES=-middle-finger` turns it off).
pub const FEATURE: &str = game_core::feature_ids::MIDDLE_FINGER;

/// What the left controller says in one step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inputs {
    /// Seconds since the last step.
    pub dt: f32,
    /// Left grip and trigger, 0 to 1.
    pub grip: f32,
    pub trigger: f32,
    /// The index finger on the trigger and the thumb on a control, by capacitive touch.
    pub trigger_touch: bool,
    pub thumb_touch: bool,
    /// X or Y held.
    pub face_button: bool,
    /// The left stick, each axis -1 to 1.
    pub stick: [f32; 2],
    /// The left hand is not free: it holds a weapon or an interaction, is
    /// untracked, or the player is not on foot.
    pub busy: bool,
}

/// Whether the three fingers are in the gesture's pose now: grip let go,
/// index on the trigger, thumb on a control. Not the hand's freedom.
pub fn fingers_in_pose(i: &Inputs, t: &MiddleFinger) -> bool {
    let grip_released = i.grip <= t.grip_max;
    let index = i.trigger_touch || i.trigger >= t.trigger_min;
    let thumb = i.thumb_touch || i.face_button || i.stick.iter().any(|a| a.abs() >= t.stick_min);
    grip_released && index && thumb
}

/// What a step changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    None,
    /// The pose has held [`MiddleFinger::hold_s`].
    Started,
    /// The pose was released (or the hand became busy) while the gesture held.
    Ended,
}

/// The hold-and-release state machine: the gesture starts after the pose
/// has held `hold_s` with a free hand, and ends the step the pose is
/// released or the hand is busy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Detector {
    held_s: f32,
    active: bool,
}

impl Detector {
    /// Whether the gesture is held now.
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn step(&mut self, i: &Inputs, t: &MiddleFinger) -> Edge {
        let dt = if i.dt.is_finite() { i.dt.max(0.0) } else { 0.0 };
        if i.busy || !fingers_in_pose(i, t) {
            self.held_s = 0.0;
            return self.end();
        }
        if self.active {
            return Edge::None;
        }
        self.held_s += dt;
        if self.held_s >= t.hold_s {
            self.active = true;
            return Edge::Started;
        }
        Edge::None
    }

    /// Forgets the hold (no headset, the game left): `Ended` when it was held.
    pub fn reset(&mut self) -> Edge {
        self.held_s = 0.0;
        self.end()
    }

    fn end(&mut self) -> Edge {
        if std::mem::take(&mut self.active) { Edge::Ended } else { Edge::None }
    }
}

/// A Covenant species that reacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grunt,
    Elite,
}

/// The species of the biped whose definition has tag path `name`.
pub fn kind_of(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let leaf = name.rsplit('\\').next().unwrap_or(&name);
    let species = name.split('\\').rev().nth(1).unwrap_or("");
    // `objects\characters\grunt\grunt`, `...\elite\elite`, and their
    // variants (`grunt_ultra`, `elite_major`).
    match (species, leaf) {
        ("grunt", l) if l.starts_with("grunt") => Some(Kind::Grunt),
        ("elite", l) if l.starts_with("elite") => Some(Kind::Elite),
        _ => None,
    }
}

/// A biped the sim holds, as the reaction reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// Its actor datum (the unit's `+0x12c`).
    pub actor: u32,
    pub kind: Kind,
    pub at: V,
    pub alive: bool,
    pub team: i16,
}

/// What a candidate does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    /// An Elite goes for the player.
    Charge,
    /// A Grunt panics.
    Panic,
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: V) -> f32 {
    a.iter().map(|c| c * c).sum::<f32>().sqrt()
}

/// The actors that react to a gesture from `eye` facing `forward` (a unit
/// vector, world): living Grunts and Elites of another team than the
/// player's, within `range_wu` of the eye and inside `view_deg` of the
/// facing. Nearest first, then by datum.
pub fn select(eye: V, forward: V, player_team: i16, candidates: &[Candidate], t: &MiddleFinger) -> Vec<(u32, Reaction)> {
    let cos = t.view_deg.to_radians().cos();
    let mut hits: Vec<(f32, &Candidate)> = candidates
        .iter()
        .filter(|c| c.alive && c.team >= 0 && c.team != player_team)
        .filter_map(|c| {
            let to = sub(c.at, eye);
            let d = length(to);
            if !d.is_finite() || d > t.range_wu {
                return None;
            }
            // On top of the eye is in view (no direction to compare).
            let facing = d < 1e-4 || to.iter().zip(&forward).map(|(a, b)| a * b).sum::<f32>() / d >= cos;
            facing.then_some((d, c))
        })
        .collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.actor.cmp(&b.1.actor)));
    hits.into_iter()
        .map(|(_, c)| (c.actor, match c.kind {
            Kind::Elite => Reaction::Charge,
            Kind::Grunt => Reaction::Panic,
        }))
        .collect()
}

/// The `ai` reference one actor datum names: the top two bits 2, the actor's
/// index in the low word (`engine::hs_runtime::ai`, "one actor").
pub fn ai_reference(actor: u32) -> u32 {
    0x8000_0000 | (actor & 0xffff)
}

/// Retail's `ai_berserk(ai, boolean)`, the function the HaloScript builtin
/// calls: `ecx` the `ai` reference, `ebx` the flag.
pub const AI_BERSERK: u32 = 0x0027_5b20;

#[cfg(feature = "gpu")]
pub use glue::{Frame, drive, install};

#[cfg(feature = "gpu")]
mod glue {
    use std::sync::{Arc, Mutex};
    use timeline::host_clock::Instant;

    use guest_layout::{GuestMemory, MemFault};
    use hooks::{Builder, Feature, Manifest, Registry};

    use super::*;

    /// What hand aim hands over each tick.
    pub struct Frame {
        pub head: Option<([f32; 4], [f32; 3])>,
        /// The left controller is posted and usable.
        pub left: bool,
        pub rig: Option<f32>,
        /// The retail camera, the rig's origin in the world.
        pub camera: Option<V>,
    }

    #[derive(Default)]
    struct State {
        detector: Detector,
        at: Option<Instant>,
        names: Option<(String, std::collections::HashMap<u32, String>)>,
        /// Actors to react at the next tick's start.
        pending: Vec<(u32, Reaction)>,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);
    static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
        f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(State::default))
    }

    /// One tick of the detector, from hand aim's row after it admitted the
    /// tick's inputs. Publishes the gesture to the renderer and, on its
    /// start in a solo campaign, picks the actors to react.
    pub fn drive(m: &dyn GuestMemory, frame: &Frame) {
        use std::sync::atomic::Ordering;
        if !ENABLED.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        let tuning = vr_tuning::get().middle_finger;
        let headset = input_hands::headset::Headset::global();
        let pad = headset.newest(now).filter(|(_, age)| *age <= input_hands::hands::HELD_FOR).map(|(p, _)| p);
        // The player's own unit: on foot (a biped) and its left weapon slot.
        let unit = crate::skulls_custom::local_units(m)
            .ok()
            .and_then(|u| u.into_iter().next())
            .filter(|u| u.kind == guest_layout::view::objects::BIPED);
        let dual = unit.is_some_and(|u| m.u8(u.body + guest_layout::unit::Unit::LEFT_WEAPON_INDEX.offset).is_ok_and(|i| (0..4).contains(&(i as i8))));
        let busy = !frame.left
            || unit.is_none()
            || dual
            || input_hands::gun_aim::held().orientation.is_some()
            || crate::hand_authority::owned()[0];
        let edge = with(|s| {
            let dt = s.at.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(0.1));
            let Some(pad) = pad else { return s.detector.reset() };
            use input_hands::headset::touch;
            let inputs = Inputs {
                dt,
                grip: pad.lg,
                trigger: pad.lt,
                trigger_touch: pad.touch & touch::LEFT_TRIGGER != 0,
                thumb_touch: pad.touch & touch::LEFT_THUMB != 0,
                face_button: pad.b & (input_hands::headset::bit::X | input_hands::headset::bit::Y) != 0,
                stick: [pad.lx, pad.ly],
                busy,
            };
            s.detector.step(&inputs, &tuning)
        });
        native_render::hand_pose::set_middle_finger(with(|s| s.detector.active()));
        if edge != Edge::Started {
            return;
        }
        let (Some((head_q, head_p)), Some(rig), Some(camera), Some(unit)) = (frame.head, frame.rig, frame.camera, unit) else { return };
        if !solo_campaign(m) {
            return;
        }
        let (_, forward, _) = input_hands::hand_aim::gun_frame(rig, head_p, head_q);
        let team = m.u16(unit.body + guest_layout::unit::Unit::TEAM.offset).map_or(-1, |t| t as i16);
        let picked = with(|s| {
            let candidates = candidates(m, &mut s.names, camera, tuning.range_wu);
            select(camera, forward, team, &candidates, &tuning)
        });
        if !picked.is_empty() {
            logging::info!(target: "middle_finger", "{} Covenant react", picked.len());
            with(|s| s.pending = picked);
        }
    }

    /// A solo campaign: a local session no Live rule refuses, in the
    /// campaign. Co-op, a lockstep or networked session and a film do not
    /// take the reaction.
    fn solo_campaign(m: &dyn GuestMemory) -> bool {
        let view = crate::agent_glue::session_view(m).settle();
        view.kind == agent_proto::sim::SessionKind::Local
            && view.campaign == Some(true)
            && crate::agent_glue::live_edit_refusal(m).is_none()
    }

    /// The Grunts and Elites near `around`.
    fn candidates(m: &dyn GuestMemory, names: &mut Option<(String, std::collections::HashMap<u32, String>)>, around: V, range_wu: f32) -> Vec<Candidate> {
        let Ok(Some(objects)) = guest_layout::view::objects::array(m) else { return Vec::new() };
        let Ok(live) = objects.live(m, 2048) else { return Vec::new() };
        let mut out = Vec::new();
        for (_, h) in live {
            if h.kind(m).ok() != Some(guest_layout::view::objects::BIPED) {
                continue;
            }
            let Ok(body) = h.body(m) else { continue };
            if body == 0 {
                continue;
            }
            let Ok(at) = vec3(m, body + guest_layout::object::Object::POSITION.offset) else { continue };
            if length(sub(at, around)) > range_wu {
                continue;
            }
            let actor = m.u32(body + guest_layout::unit::Unit::ACTOR.offset).unwrap_or(u32::MAX);
            if actor == u32::MAX {
                continue;
            }
            let def = m.u32(body + guest_layout::object::Object::DEFINITION.offset).unwrap_or(u32::MAX);
            let Some(kind) = crate::grunt_carry_glue::tag_name(names, m, def).and_then(kind_of) else { continue };
            let health = m.f32(body + guest_layout::object::Object::HEALTH.offset).unwrap_or(0.0);
            let damage = m.u16(body + guest_layout::object::Object::DAMAGE_FLAGS.offset).unwrap_or(u16::MAX);
            out.push(Candidate {
                actor,
                kind,
                at,
                alive: health > 0.0 && damage & (1 << 2) == 0,
                team: m.u16(body + guest_layout::unit::Unit::TEAM.offset).map_or(-1, |t| t as i16),
            });
        }
        out
    }

    fn vec3(m: &dyn GuestMemory, at: u32) -> Result<V, MemFault> {
        Ok([m.f32(at)?, m.f32(at + 4)?, m.f32(at + 8)?])
    }

    /// The reactions' guest calls, then the tick.
    async fn react_and_tick(
        cx: guest_layout::entry::Cx,
        actors: Vec<(u32, Reaction)>,
        reentry: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<guest_layout::entry::Ret, guest_layout::entry::EntryError> {
        use guest_layout::entry::{GuestCall, Ret};
        use std::sync::atomic::Ordering;
        for (actor, _) in actors {
            cx.call(GuestCall::new(AI_BERSERK).ecx(ai_reference(actor)).ebx(1)).await?;
        }
        reentry.store(true, Ordering::SeqCst);
        let r = cx.call(GuestCall::new(guest_layout::points::GAME_TICK.base)).await;
        reentry.store(false, Ordering::SeqCst);
        r?;
        Ok(Ret::new(0, 0))
    }

    /// The feature.
    pub struct MiddleFingerGlue;

    impl Feature for MiddleFingerGlue {
        fn manifest(&self) -> Manifest {
            Manifest::new(FEATURE, "Flip off the Covenant with the free left hand in the headset")
                .doc("docs/extensions/game/vr-head-look.md")
        }

        fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
            ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
            b.calls_guest_slice(&[AI_BERSERK, guest_layout::points::GAME_TICK.base]);
            let reentry = Arc::new(std::sync::atomic::AtomicBool::new(false));
            b.tick().before("middle finger: the Covenant react", move |call| {
                use std::sync::atomic::Ordering;
                if reentry.load(Ordering::SeqCst) {
                    return Ok(hooks::TickFlow::Continue);
                }
                let actors = with(|s| std::mem::take(&mut s.pending));
                if actors.is_empty() {
                    return Ok(hooks::TickFlow::Continue);
                }
                let reentry = Arc::clone(&reentry);
                call.answer_async(move |cx| -> guest_layout::entry::EntryFuture {
                    Box::pin(react_and_tick(cx, actors, reentry))
                })
            })
            // Inside the co-op lobby setups, which re-enter the tick too;
            // Firefight's entries and the rules scripts run inside this one
            // (they order after `feature_ids::MIDDLE_FINGER`).
            .after_feature(game_core::coop_probe::ID)
            .after_feature(game_core::coop_probe::LIVE_ID)
            .after_feature(game_core::coop_live::FEATURE);
            // Actors picked and not yet told are in no saved state.
            b.snapshot(hooks::SnapshotPolicy::forbid_while(|| {
                with(|s| !s.pending.is_empty()).then(|| "Covenant are about to react to the gesture".to_string())
            }));
            Ok(())
        }
    }

    /// Adds the feature to `registry`.
    pub fn install(registry: &mut Registry) -> anyhow::Result<bool> {
        let added = registry.add(&MiddleFingerGlue).map_err(|e| anyhow::anyhow!("middle finger: {e}"))?;
        if !added {
            ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
            native_render::hand_pose::set_middle_finger(false);
            logging::info!(target: "middle_finger", "off (H2_FEATURES)");
        }
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> MiddleFinger {
        MiddleFinger::default()
    }

    /// The pose: grip let go, finger on the trigger, thumb on the stick.
    fn pose(dt: f32) -> Inputs {
        Inputs { dt, grip: 0.0, trigger_touch: true, thumb_touch: true, ..Inputs::default() }
    }

    fn run(d: &mut Detector, i: Inputs, steps: usize) -> Vec<Edge> {
        (0..steps).map(|_| d.step(&i, &t())).collect()
    }

    #[test]
    fn the_pose_wants_the_grip_let_go_the_index_on_the_trigger_and_the_thumb_on_a_control() {
        let t = t();
        assert!(fingers_in_pose(&pose(0.0), &t));
        assert!(!fingers_in_pose(&Inputs { grip: 0.8, ..pose(0.0) }, &t), "a held grip is a fist");
        assert!(!fingers_in_pose(&Inputs { trigger_touch: false, ..pose(0.0) }, &t), "no finger on the trigger");
        assert!(!fingers_in_pose(&Inputs { thumb_touch: false, ..pose(0.0) }, &t), "no thumb on a control");
        // Without capacitive touch (a headset app that sends none) the analog and buttons stand in.
        let analog = Inputs { trigger_touch: false, thumb_touch: false, trigger: 0.5, ..pose(0.0) };
        assert!(!fingers_in_pose(&analog, &t), "the thumb is still missing");
        assert!(fingers_in_pose(&Inputs { face_button: true, ..analog }, &t));
        assert!(fingers_in_pose(&Inputs { stick: [0.0, -0.6], ..analog }, &t));
        assert!(!fingers_in_pose(&Inputs { stick: [0.1, 0.1], ..analog }, &t), "a resting stick is not a thumb");
        assert!(fingers_in_pose(&Inputs { grip: t.grip_max, ..pose(0.0) }, &t), "the threshold is inclusive");
    }

    #[test]
    fn it_starts_after_the_hold_once_and_ends_on_the_release() {
        let mut d = Detector::default();
        // 0.25 s at 30 Hz: the 8th step reaches it (7 x 1/30 s is under, 8 is over).
        let edges = run(&mut d, pose(1.0 / 30.0), 7);
        assert!(edges.iter().all(|e| *e == Edge::None) && !d.active(), "{edges:?}");
        assert_eq!(d.step(&pose(1.0 / 30.0), &t()), Edge::Started);
        assert!(d.active());
        assert_eq!(run(&mut d, pose(1.0 / 30.0), 30), vec![Edge::None; 30], "it starts once");
        assert!(d.active());
        let released = Inputs { grip: 1.0, ..pose(1.0 / 30.0) };
        assert_eq!(d.step(&released, &t()), Edge::Ended);
        assert!(!d.active());
        assert_eq!(d.step(&released, &t()), Edge::None, "ending is one edge");
    }

    #[test]
    fn a_pose_released_before_the_hold_never_starts_and_the_hold_begins_again() {
        let mut d = Detector::default();
        run(&mut d, pose(0.1), 2); // 0.2 s
        assert!(!d.active());
        assert_eq!(d.step(&Inputs { trigger_touch: false, ..pose(0.1) }, &t()), Edge::None);
        // 0.2 s again is not enough: the first 0.2 s was forgotten.
        assert_eq!(run(&mut d, pose(0.1), 2), vec![Edge::None; 2]);
        assert_eq!(d.step(&pose(0.1), &t()), Edge::Started);
    }

    #[test]
    fn a_busy_left_hand_never_starts_and_ends_a_held_gesture() {
        let mut d = Detector::default();
        let busy = Inputs { busy: true, ..pose(0.1) };
        assert_eq!(run(&mut d, busy, 10), vec![Edge::None; 10], "a weapon in the hand, or the support engaged");
        assert!(!d.active());
        assert_eq!(run(&mut d, pose(0.1), 3), vec![Edge::None, Edge::None, Edge::Started]);
        assert_eq!(d.step(&busy, &t()), Edge::Ended, "taking a weapon ends it");
        // Still posed and now free: the hold starts again from nothing.
        assert_eq!(run(&mut d, pose(0.1), 2), vec![Edge::None; 2]);
        assert_eq!(d.step(&pose(0.1), &t()), Edge::Started);
    }

    #[test]
    fn a_reset_ends_a_held_gesture_and_a_bad_step_time_counts_nothing() {
        let mut d = Detector::default();
        run(&mut d, pose(0.1), 3);
        assert!(d.active());
        assert_eq!(d.reset(), Edge::Ended);
        assert_eq!(d.reset(), Edge::None);
        for dt in [f32::NAN, -1.0, f32::INFINITY] {
            assert_eq!(d.step(&pose(dt), &t()), Edge::None, "{dt}");
        }
        assert!(!d.active());
    }

    #[test]
    fn the_covenant_species_come_from_the_tag_path() {
        assert_eq!(kind_of("objects\\characters\\grunt\\grunt"), Some(Kind::Grunt));
        assert_eq!(kind_of("objects\\characters\\elite\\elite"), Some(Kind::Elite));
        assert_eq!(kind_of("Objects\\Characters\\Elite\\Elite_Major"), Some(Kind::Elite));
        assert_eq!(kind_of("objects\\characters\\grunt\\grunt_ultra"), Some(Kind::Grunt));
        for other in ["objects\\characters\\jackal\\jackal", "objects\\characters\\brute\\brute", "objects\\characters\\masterchief\\masterchief", "elite"] {
            assert_eq!(kind_of(other), None, "{other}");
        }
    }

    fn at(actor: u32, kind: Kind, x: f32, y: f32) -> Candidate {
        Candidate { actor, kind, at: [x, y, 0.0], alive: true, team: 3 }
    }

    #[test]
    fn the_covenant_in_range_and_in_view_react_by_species() {
        let eye = [0.0; 3];
        let forward = [1.0, 0.0, 0.0];
        let crowd = [
            at(1, Kind::Elite, 10.0, 0.0),    // ahead, in range
            at(2, Kind::Grunt, 12.0, 3.0),    // ahead and a little off
            at(3, Kind::Grunt, 25.0, 0.0),    // ahead, out of range
            at(4, Kind::Elite, -10.0, 0.0),   // behind
            at(5, Kind::Grunt, 0.0, 10.0),    // beside, out of view (90 degrees)
            Candidate { alive: false, ..at(6, Kind::Grunt, 5.0, 0.0) },
            Candidate { team: 1, ..at(7, Kind::Elite, 6.0, 0.0) },      // the player's team
            Candidate { team: -1, ..at(8, Kind::Elite, 6.0, 0.0) },     // no team
        ];
        let got = select(eye, forward, 1, &crowd, &t());
        assert_eq!(got, vec![(1, Reaction::Charge), (2, Reaction::Panic)]);
    }

    #[test]
    fn the_range_and_the_view_edges_are_inclusive_and_nearest_comes_first() {
        let tune = MiddleFinger { range_wu: 20.0, view_deg: 45.0, ..t() };
        let forward = [1.0, 0.0, 0.0];
        let edge = (45f32 - 0.1).to_radians();
        let crowd = [
            at(9, Kind::Grunt, 20.0, 0.0),
            at(8, Kind::Elite, 10.0 * edge.cos(), 10.0 * edge.sin()),
            at(7, Kind::Elite, 3.0, 0.0),
            at(6, Kind::Grunt, 10.0 * (46f32.to_radians()).cos(), 10.0 * 46f32.to_radians().sin()),
        ];
        let got = select([0.0; 3], forward, 1, &crowd, &tune);
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), vec![7, 8, 9], "{got:?}");
        // A narrow view takes only what the head faces.
        let narrow = MiddleFinger { view_deg: 5.0, ..tune };
        assert_eq!(select([0.0; 3], forward, 1, &crowd, &narrow).iter().map(|g| g.0).collect::<Vec<_>>(), vec![7, 9]);
        // The head turned: the view follows it, not the world's x axis.
        let turned = select([0.0; 3], [0.0, 1.0, 0.0], 1, &[at(1, Kind::Elite, 0.0, 8.0), at(2, Kind::Elite, 8.0, 0.0)], &tune);
        assert_eq!(turned, vec![(1, Reaction::Charge)]);
        assert!(select([0.0; 3], forward, 1, &[], &tune).is_empty());
    }

    #[test]
    fn an_actor_is_named_by_its_index_in_an_ai_reference() {
        assert_eq!(ai_reference(0x1234_0056), 0x8000_0056);
        assert_eq!(ai_reference(5) >> 30, 2, "one actor");
    }
}
