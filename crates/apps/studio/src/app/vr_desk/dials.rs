//! What of the VR tuning is set by a person on the VR page: comfort, the
//! menu's panel, the HUD and the lens the page looks through
//! (docs/apps/studio/design/vr.md, "Comfort" and "Menus and HUD"). Each is a
//! [`Dial`] on one number of [`VrTuning`]; the page's rows, `vr.comfort` and
//! the starting sets all go by [`DIALS`].

use workspace::vr_tuning::{Tuning as VrTuning, WalkBy};

/// How far a step turns when stepping is chosen and no angle is set.
const STEP_DEG: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Turning,
    Walking,
    Height,
    Menu,
    Hud,
    Lens,
    Edges,
}

impl Group {
    pub const ALL: [Group; 7] = [Group::Turning, Group::Walking, Group::Height, Group::Menu, Group::Hud, Group::Lens, Group::Edges];
    /// Those of comfort.
    pub const COMFORT: [Group; 3] = [Group::Turning, Group::Walking, Group::Height];
    /// Those that stand in the picture.
    pub const PLACED: [Group; 3] = [Group::Menu, Group::Hud, Group::Lens];

    pub fn id(self) -> &'static str {
        match self {
            Self::Turning => "turning",
            Self::Walking => "walking",
            Self::Height => "height",
            Self::Menu => "menu",
            Self::Hud => "hud",
            Self::Lens => "lens",
            Self::Edges => "edges",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Turning => "Turning",
            Self::Walking => "Walking",
            Self::Height => "Height",
            Self::Menu => "Menu",
            Self::Hud => "HUD",
            Self::Lens => "Lens of the stand-in",
            Self::Edges => "Edges of the picture",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Number { unit: &'static str, ends: [f32; 2], decimals: usize },
    /// The value is the word's place.
    Choice(&'static [&'static str]),
}

type Read = fn(&VrTuning) -> f32;
type Write = fn(&mut VrTuning, f32);

/// One thing a person sets.
#[derive(Clone, Copy, Debug)]
pub struct Dial {
    pub id: &'static str,
    pub group: Group,
    pub name: &'static str,
    pub does: &'static str,
    pub kind: Kind,
    read: Read,
    write: Write,
}

const fn number(unit: &'static str, lo: f32, hi: f32, decimals: usize) -> Kind {
    Kind::Number { unit, ends: [lo, hi], decimals }
}

const DEG: &str = "\u{b0}";

/// In the page's order.
pub const DIALS: [Dial; 24] = [
    Dial {
        id: "turn",
        group: Group::Turning,
        name: "Right stick turns",
        does: "Smoothly while it is held, or by one step a push",
        kind: Kind::Choice(&["Smoothly", "In steps"]),
        read: |t| f32::from(t.hand_aim.turn_step_deg > 0.0),
        write: |t, v| {
            t.hand_aim.turn_step_deg = match v >= 0.5 {
                true if t.hand_aim.turn_step_deg > 0.0 => t.hand_aim.turn_step_deg,
                true => STEP_DEG,
                false => 0.0,
            }
        },
    },
    Dial {
        id: "turn_step_deg",
        group: Group::Turning,
        name: "A step",
        does: "How far one push of the stick turns, at once",
        kind: number(DEG, 5.0, 90.0, 0),
        read: |t| t.hand_aim.turn_step_deg,
        write: |t, v| t.hand_aim.turn_step_deg = v,
    },
    Dial {
        id: "turn_rate_deg",
        group: Group::Turning,
        name: "Speed",
        does: "How far it turns in a second with the stick held over",
        kind: number("\u{b0}/s", 30.0, 360.0, 0),
        read: |t| t.hand_aim.turn_rate.to_degrees(),
        write: |t, v| t.hand_aim.turn_rate = v.to_radians(),
    },
    Dial {
        id: "turn_dead",
        group: Group::Turning,
        name: "Stick lets go under",
        does: "How far the stick goes before it turns anything",
        kind: number("%", 0.0, 60.0, 0),
        read: |t| t.hand_aim.turn_dead * 100.0,
        write: |t, v| t.hand_aim.turn_dead = v / 100.0,
    },
    Dial {
        id: "walk_by",
        group: Group::Walking,
        name: "Forward is where",
        does: "What the left stick walks towards",
        kind: Kind::Choice(&["The head looks", "The hand points"]),
        read: |t| f32::from(t.hand_aim.walk_by == WalkBy::Hand),
        write: |t, v| t.hand_aim.walk_by = if v >= 0.5 { WalkBy::Hand } else { WalkBy::Head },
    },
    Dial {
        id: "walk_deadband_deg",
        group: Group::Walking,
        name: "Keeps straight within",
        does: "A turn smaller than this does not bend the way walked",
        kind: number(DEG, 0.0, 30.0, 0),
        read: |t| t.hand_aim.walk_deadband_deg,
        write: |t, v| t.hand_aim.walk_deadband_deg = v,
    },
    Dial {
        id: "lift_cm",
        group: Group::Height,
        name: "Raised by",
        does: "Lifts the eyes and the hands above where the game has them",
        kind: number("cm", -50.0, 50.0, 0),
        read: |t| t.eye_height.lift_m * 100.0,
        write: |t, v| t.eye_height.lift_m = v / 100.0,
    },
    Dial {
        id: "below_cm",
        group: Group::Height,
        name: "Bends down to",
        does: "The furthest the eyes go below standing. A crouch in the game is 67 cm",
        kind: number("cm", 10.0, 120.0, 0),
        read: |t| t.eye_height.below_m * 100.0,
        write: |t, v| t.eye_height.below_m = v / 100.0,
    },
    Dial {
        id: "above_cm",
        group: Group::Height,
        name: "Reaches up to",
        does: "The furthest the eyes go above standing",
        kind: number("cm", 5.0, 100.0, 0),
        read: |t| t.eye_height.above_m * 100.0,
        write: |t, v| t.eye_height.above_m = v / 100.0,
    },
    Dial {
        id: "menu_distance_m",
        group: Group::Menu,
        name: "Away",
        does: "How far ahead of the head the menu stands",
        kind: number("m", 0.5, 6.0, 2),
        read: |t| t.menu.distance_m,
        write: |t, v| t.menu.distance_m = v,
    },
    Dial {
        id: "menu_width_m",
        group: Group::Menu,
        name: "Wide",
        does: "How wide the menu is. Its height follows the picture's shape",
        kind: number("m", 0.4, 6.0, 2),
        read: |t| t.menu.width_m,
        write: |t, v| t.menu.width_m = v,
    },
    Dial {
        id: "menu_drop_cm",
        group: Group::Menu,
        name: "Below the eyes",
        does: "How far its middle is under the height of the eyes",
        kind: number("cm", -100.0, 100.0, 0),
        read: |t| t.menu.drop_m * 100.0,
        write: |t, v| t.menu.drop_m = v / 100.0,
    },
    Dial {
        id: "laser",
        group: Group::Menu,
        name: "Pointer in",
        does: "The hand that points at a menu and presses in it",
        kind: Kind::Choice(&["The right hand", "The left hand"]),
        read: |t| f32::from(t.menu.dominant_left),
        write: |t, v| t.menu.dominant_left = v >= 0.5,
    },
    Dial {
        id: "menu_view_deg",
        group: Group::Menu,
        name: "Stays put within",
        does: "The menu comes round once the head has turned this far from it",
        kind: number(DEG, 10.0, 90.0, 0),
        read: |t| t.menu.follow_view_deg,
        write: |t, v| t.menu.follow_view_deg = v,
    },
    Dial {
        id: "menu_delay_s",
        group: Group::Menu,
        name: "Waits",
        does: "How long it stays out of view before it comes round",
        kind: number("s", 0.1, 5.0, 1),
        read: |t| t.menu.follow_delay_s,
        write: |t, v| t.menu.follow_delay_s = v,
    },
    Dial {
        id: "screen_distance_m",
        group: Group::Menu,
        name: "Cutscene, away",
        does: "How far ahead a cutscene's screen stands, at the height of the eyes",
        kind: number("m", 1.0, 12.0, 1),
        read: |t| t.menu.cinema_distance_m,
        write: |t, v| t.menu.cinema_distance_m = v,
    },
    Dial {
        id: "screen_width_m",
        group: Group::Menu,
        name: "Cutscene, wide",
        does: "How wide a cutscene's screen is",
        kind: number("m", 1.0, 15.0, 1),
        read: |t| t.menu.cinema_width_m,
        write: |t, v| t.menu.cinema_width_m = v,
    },
    Dial {
        id: "hud_distance_m",
        group: Group::Hud,
        name: "Away",
        does: "How far ahead of the eyes the HUD hangs. It turns with the head",
        kind: number("m", 0.3, 3.0, 2),
        read: |t| t.hud.distance_m,
        write: |t, v| (t.hud.distance_m, t.hud.layer_distance_m) = (v, v),
    },
    Dial {
        id: "hud_width_deg",
        group: Group::Hud,
        name: "Takes in",
        does: "How much of the view the HUD spans, from side to side",
        kind: number(DEG, 20.0, 110.0, 0),
        read: |t| t.hud.width_deg,
        write: |t, v| {
            let (half, now) = ((v.to_radians() * 0.5).tan(), t.hud);
            // Its shape stays.
            let tall = half * now.height_m() / now.width_m();
            (t.hud.width_deg, t.hud.layer_fov_deg) = (v, v);
            t.hud.height_deg = (2.0 * tall.atan()).to_degrees();
        },
    },
    Dial {
        id: "hud_strength",
        group: Group::Hud,
        name: "Strength",
        does: "How solid the HUD is drawn. 1 is as the original draws it",
        kind: number("\u{d7}", 0.5, 4.0, 1),
        read: |t| t.hud.alpha_gain,
        write: |t, v| t.hud.alpha_gain = v,
    },
    Dial {
        id: "eyes_mm",
        group: Group::Lens,
        name: "Between the eyes",
        does: "Of the headset that is not there. A real one brings its own",
        kind: number("mm", 54.0, 74.0, 0),
        read: |t| t.bench.ipd_m * 1000.0,
        write: |t, v| t.bench.ipd_m = v / 1000.0,
    },
    Dial {
        id: "lens_wide_deg",
        group: Group::Lens,
        name: "Sees across",
        does: "The field of view of one eye, side to side. A real headset brings its own",
        kind: number(DEG, 60.0, 130.0, 0),
        read: |t| (t.bench.fov[1] - t.bench.fov[0]).to_degrees(),
        write: |t, v| {
            let half = v.to_radians() * 0.5;
            (t.bench.fov[0], t.bench.fov[1]) = (-half, half);
        },
    },
    Dial {
        id: "lens_high_deg",
        group: Group::Lens,
        name: "Sees up and down",
        does: "The field of view of one eye, up and down. A real headset brings its own",
        kind: number(DEG, 60.0, 130.0, 0),
        read: |t| (t.bench.fov[2] - t.bench.fov[3]).to_degrees(),
        write: |t, v| {
            let half = v.to_radians() * 0.5;
            (t.bench.fov[2], t.bench.fov[3]) = (half, -half);
        },
    },
    Dial {
        id: "edge_detail",
        group: Group::Edges,
        name: "Edge detail",
        does: "Pixels a degree outside the middle. The middle keeps all of its own",
        kind: number("/\u{b0}", 4.0, 18.0, 1),
        read: |t| t.stream.periphery_ppd,
        write: |t, v| t.stream.periphery_ppd = v,
    },
];

pub fn dial(id: &str) -> Option<&'static Dial> {
    DIALS.iter().find(|d| d.id == id)
}

impl Dial {
    pub fn of(&self, t: &VrTuning) -> f32 {
        (self.read)(t)
    }

    /// Set it, held to its ends. What cannot run is refused.
    pub fn put(&self, t: &VrTuning, v: f32) -> Result<VrTuning, String> {
        if !v.is_finite() {
            return Err(format!("{} is a number", self.name));
        }
        let v = match self.kind {
            Kind::Number { ends: [lo, hi], .. } => v.clamp(lo, hi),
            Kind::Choice(words) => v.round().clamp(0.0, words.len() as f32 - 1.0),
        };
        let mut to = *t;
        (self.write)(&mut to, v);
        to.check()?;
        Ok(to)
    }

    /// Its value in words.
    pub fn words(&self, t: &VrTuning) -> String {
        let v = self.of(t);
        match self.kind {
            Kind::Number { unit, decimals, .. } => format!("{v:.decimals$} {unit}"),
            Kind::Choice(words) => words[(v as usize).min(words.len() - 1)].to_owned(),
        }
    }

    /// Why setting it does nothing now.
    pub fn off(&self, t: &VrTuning) -> Option<&'static str> {
        let steps = t.hand_aim.turn_step_deg > 0.0;
        match self.id {
            "turn_step_deg" if !steps => Some("The stick turns smoothly"),
            "turn_rate_deg" if steps => Some("The stick turns in steps"),
            _ => None,
        }
    }
}

/// A named place to start from. What it leaves out stays as it is.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    /// Empty puts every dial of comfort back to what ships.
    pub sets: &'static [(&'static str, f32)],
}

pub const STARTS: [Start; 4] = [
    Start { id: "shipped", name: "As shipped", does: "What the game has without a change", sets: &[] },
    Start {
        id: "gentle",
        name: "Gentle",
        does: "Turns in steps of 30 degrees and walks where the head looks",
        sets: &[("turn", 1.0), ("turn_step_deg", 30.0), ("walk_by", 0.0), ("walk_deadband_deg", 10.0)],
    },
    Start {
        id: "seated",
        name: "Seated",
        does: "Turns in wide steps, with the menu nearer and lower",
        sets: &[("turn", 1.0), ("turn_step_deg", 45.0), ("above_cm", 30.0), ("menu_distance_m", 1.5), ("menu_width_m", 1.3), ("menu_drop_cm", 15.0)],
    },
    Start {
        id: "quick",
        name: "Quick",
        does: "Turns smoothly and faster, and walks where the hand points",
        sets: &[("turn", 0.0), ("turn_rate_deg", 200.0), ("walk_by", 1.0), ("walk_deadband_deg", 0.0)],
    },
];

pub fn start(id: &str) -> Option<&'static Start> {
    STARTS.iter().find(|s| s.id == id)
}

/// The shipped HUD, but for how far its reticle stands, which no dial sets.
fn vr_hud(ships: VrTuning, aim_stub: f32) -> workspace::vr_tuning::Hud {
    workspace::vr_tuning::Hud { aim_stub, ..ships.hud }
}

impl Start {
    pub fn put(&self, t: &VrTuning) -> Result<VrTuning, String> {
        let mut to = *t;
        if self.sets.is_empty() {
            let ships = VrTuning::default();
            for d in DIALS.iter().filter(|d| !matches!(d.group, Group::Lens | Group::Edges)) {
                (d.write)(&mut to, d.of(&ships));
            }
            // A dial that shares a number with another leaves it to the last.
            to.hand_aim.turn_step_deg = ships.hand_aim.turn_step_deg;
            to.hud = vr_hud(ships, to.hud.aim_stub);
            to.check()?;
            return Ok(to);
        }
        for (id, v) in self.sets {
            to = dial(id).ok_or_else(|| format!("no dial {id}"))?.put(&to, *v)?;
        }
        Ok(to)
    }

    /// Whether everything it sets is so already.
    pub fn is(&self, t: &VrTuning) -> bool {
        self.put(t).is_ok_and(|to| DIALS.iter().all(|d| (d.of(&to) - d.of(t)).abs() < 1e-3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dial_reads_back_what_it_was_set_to_and_the_shipped_values_are_within_its_ends() {
        let ships = VrTuning::default();
        for d in &DIALS {
            assert_eq!(DIALS.iter().filter(|o| o.id == d.id).count(), 1, "{}", d.id);
            assert!(d.name.len() <= 24 && d.does.len() <= 90 && !d.does.ends_with('.'), "{}", d.id);
            let to = match d.kind {
                Kind::Number { ends: [lo, hi], .. } => {
                    let now = d.of(&ships);
                    // A step of nothing is what "smoothly" is.
                    assert!(d.id == "turn_step_deg" || (lo..=hi).contains(&now), "{} ships at {now}", d.id);
                    (lo + hi) * 0.5
                }
                Kind::Choice(words) => words.len() as f32 - 1.0,
            };
            let set = d.put(&ships, to).unwrap_or_else(|why| panic!("{}: {why}", d.id));
            assert!((d.of(&set) - to).abs() < 1e-2, "{}: {} for {to}", d.id, d.of(&set));
            assert!(d.put(&ships, f32::NAN).is_err());
            assert!(d.put(&ships, 1e9).is_ok() && d.put(&ships, -1e9).is_ok(), "{} is held to its ends", d.id);
        }
    }

    #[test]
    fn stepping_has_an_angle_and_smooth_turning_none() {
        let turn = dial("turn").unwrap();
        let steps = turn.put(&VrTuning::default(), 1.0).unwrap();
        assert_eq!(steps.hand_aim.turn_step_deg, STEP_DEG);
        assert!(dial("turn_rate_deg").unwrap().off(&steps).is_some());
        let wide = dial("turn_step_deg").unwrap().put(&steps, 45.0).unwrap();
        assert_eq!(turn.put(&wide, 1.0).unwrap(), wide, "choosing it again keeps the angle");
        assert_eq!(turn.put(&wide, 0.0).unwrap().hand_aim.turn_step_deg, 0.0);
    }

    #[test]
    fn the_hud_keeps_its_shape_when_it_grows() {
        let ships = VrTuning::default().hud;
        let hud = dial("hud_width_deg").unwrap().put(&VrTuning::default(), 90.0).unwrap().hud;
        assert!((hud.width_m() / hud.height_m() - ships.width_m() / ships.height_m()).abs() < 1e-3);
        assert_eq!(hud.layer_fov_deg, 90.0, "the headset's own layer goes with it");
    }

    #[test]
    fn a_starting_set_is_known_again_and_the_shipped_one_changes_no_default() {
        let ships = VrTuning::default();
        assert!(STARTS[0].is(&ships));
        assert_eq!(STARTS[0].put(&ships).unwrap().hand_aim, ships.hand_aim);
        for s in &STARTS[1..] {
            let to = s.put(&ships).unwrap();
            assert!(s.is(&to) && !s.is(&ships), "{}", s.id);
            assert!(STARTS[0].is(&STARTS[0].put(&to).unwrap()), "{} goes back", s.id);
        }
    }
}
