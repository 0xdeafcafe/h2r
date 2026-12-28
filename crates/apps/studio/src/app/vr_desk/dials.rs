//! What of the VR tuning is set by a person on the VR page: comfort, the
//! menu's panel, the HUD and the lens the page looks through
//! (docs/apps/studio/design/vr.md, "Comfort" and "Menus and HUD"). Each is a
//! [`Dial`] on one number of [`VrTuning`]; the page's rows, `vr.comfort` and
//! the starting sets all go by [`DIALS`].

use workspace::vr_tuning::{Tuning as VrTuning, WalkBy};

/// Fixed on the desk, including for files made with earlier tools. The
/// stick already turns continuously. The tuning's `snap` is aim assist.
pub(crate) fn fixed(mut t: VrTuning) -> VrTuning {
    t.hand_aim.walk_by = WalkBy::Head;
    if !t.hand_aim.turn_rate.is_finite() || t.hand_aim.turn_rate <= 0.0 {
        t.hand_aim.turn_rate = VrTuning::default().hand_aim.turn_rate;
    }
    t.own_body.enabled = true;
    t.own_body.only = false;
    t.arm_ik.enabled = true;
    t.arm_ik.upper_arm = true;
    t
}

/// Only inset foveation (the tuning default) has a separate centre and
/// periphery. A warped eye's density also needs the headset's projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Centre {
    Inset(f32),
    Warp,
}

pub(crate) fn inset_ppd(t: &VrTuning) -> Option<f32> {
    (t.stream.foveation == VrTuning::default().stream.foveation).then_some(t.stream.inset_ppd)
}

/// The first profile defines the density. A subsequent load may improve
/// it, but must not give up centre detail.
pub(super) fn loaded(t: VrTuning, active: Option<f32>) -> VrTuning {
    let mut t = fixed(t);
    if let (Some(ppd), Some(active)) = (inset_ppd(&t), active) {
        t.stream.inset_ppd = ppd.max(active);
    }
    t
}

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
pub const DIALS: [Dial; 21] = [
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

/// Versions of the menu tuning differ in the controls they publish. Use
/// the same serialised fields as TuningDesk::changed, including for Undo.
/// No cursor position, tracking, press or focus state lives in Studio.
pub(crate) struct MenuNumber {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub unit: &'static str,
    pub ends: [f32; 2],
    pub decimals: usize,
    pub value: f32,
    pub saved: f32,
}

pub(crate) fn pointing(now: &VrTuning, saved: &VrTuning) -> Vec<MenuNumber> {
    let (now, saved) = (serde_json::json!(now.menu), serde_json::json!(saved.menu));
    let fields = [
        ("cursor_deg", "Cursor size", "How wide the dot looks on the panel", DEG, [0.01, 179.99], 2),
        ("smooth_ms", "Smoothing", "How long small movements are smoothed. Zero follows the hand directly", "ms", [0.0, 1000.0], 0),
        ("fast_dps", "Direct tracking", "Above this hand speed the cursor follows without smoothing", "°/s", [0.1, 3600.0], 1),
        ("press_hold_ms", "Hold while pressing", "How long the aim can stay still during a partial squeeze", "ms", [0.0, 1000.0], 0),
        ("trigger_press", "Trigger press", "Squeeze this far to click. Must be above release", "", [0.02, 1.0], 2),
        ("trigger_release", "Trigger release", "Ease back below this point to release", "", [0.01, 0.99], 2),
        ("stick_threshold", "Stick takes over", "How far the stick moves before it navigates the menu", "", [0.01, 1.0], 2),
        ("resume_deg", "Return to pointing", "How far the hand moves to take over from the stick", DEG, [0.01, 89.99], 2),
    ];
    fields.into_iter().filter_map(|(id, name, does, unit, ends, decimals)| {
        Some(MenuNumber { id, name, does, unit, ends, decimals, value: now[id].as_f64()? as f32, saved: saved[id].as_f64()? as f32 })
    }).collect()
}

/// Apply press and release together so changing both in one call does
/// not depend on key order. Unknown or absent fields are never added.
pub(crate) fn set_pointing(t: &mut VrTuning, changes: &[(&str, f32)]) -> Result<(), String> {
    let mut menu = serde_json::json!(t.menu);
    let known = pointing(t, t);
    for &(id, v) in changes {
        let row = known.iter().find(|r| r.id == id).ok_or("Unknown menu setting")?;
        if !(row.ends[0]..=row.ends[1]).contains(&v) {
            return Err(format!("{} must be between {} and {}", row.name, row.ends[0], row.ends[1]));
        }
        menu[id] = serde_json::json!(v);
    }
    if menu["trigger_release"].as_f64() >= menu["trigger_press"].as_f64() {
        return Err("Trigger release must be below trigger press".into());
    }
    let mut next = *t;
    next.menu = serde_json::from_value(menu).map_err(|_| "Could not apply the menu settings")?;
    next.check()?;
    *t = next;
    Ok(())
}

pub fn dial(id: &str) -> Option<&'static Dial> {
    DIALS.iter().find(|d| d.id == id)
}

impl Dial {
    pub fn of(&self, t: &VrTuning) -> f32 {
        (self.read)(t)
    }

    /// Set it, held to its ends. What cannot run is refused.
    pub fn put(&self, t: &VrTuning, v: f32) -> Result<VrTuning, String> {
        if let Some(why) = self.off(t) {
            return Err(why.to_owned());
        }
        if !v.is_finite() {
            return Err(format!("{} is a number", self.name));
        }
        let v = match self.kind {
            Kind::Number { ends: [lo, hi], .. } => v.clamp(lo, hi),
            Kind::Choice(words) => v.round().clamp(0.0, words.len() as f32 - 1.0),
        };
        let mut to = fixed(*t);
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
        (self.group == Group::Edges && inset_ppd(t).is_none()).then_some("The warped picture has no separate edge setting")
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
        does: "Turns slowly and ignores small turns of the head while walking",
        sets: &[("turn_rate_deg", 60.0), ("walk_deadband_deg", 10.0)],
    },
    Start {
        id: "seated",
        name: "Seated",
        does: "Turns a little slower, with the menu nearer and lower",
        sets: &[("turn_rate_deg", 90.0), ("above_cm", 30.0), ("menu_distance_m", 1.5), ("menu_width_m", 1.3), ("menu_drop_cm", 15.0)],
    },
    Start {
        id: "quick",
        name: "Quick",
        does: "Turns faster and follows every turn of the head while walking",
        sets: &[("turn_rate_deg", 200.0), ("walk_deadband_deg", 0.0)],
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
        let mut to = fixed(*t);
        if self.sets.is_empty() {
            let ships = VrTuning::default();
            for d in DIALS.iter().filter(|d| !matches!(d.group, Group::Lens | Group::Edges)) {
                (d.write)(&mut to, d.of(&ships));
            }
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
                    assert!((lo..=hi).contains(&now), "{} ships at {now}", d.id);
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
    fn every_start_and_edit_keeps_the_shoulders_head_and_centre() {
        let mut t = VrTuning::default();
        t.stream.inset_ppd = 24.0;
        t.hand_aim.walk_by = WalkBy::Hand;
        t.own_body.enabled = false;
        t.own_body.only = true;
        t.arm_ik.enabled = false;
        t.arm_ik.upper_arm = false;
        assert!(dial("walk_by").is_none());
        for set in STARTS.iter().map(|s| s.put(&t)).chain(DIALS.iter().map(|d| d.put(&t, 5.0))) {
            let to = set.unwrap();
            assert_eq!(to.hand_aim.walk_by, WalkBy::Head);
            assert!(to.own_body.enabled && !to.own_body.only && to.arm_ik.enabled && to.arm_ik.upper_arm);
            assert_eq!(inset_ppd(&to), Some(24.0));
        }
    }

    #[test]
    fn warp_has_no_independent_edge_dial() {
        let t = VrTuning::parse("stream:\n  foveation: warp\n").unwrap();
        assert_eq!(inset_ppd(&t), None);
        assert!(dial("edge_detail").unwrap().put(&t, 5.0).is_err());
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
