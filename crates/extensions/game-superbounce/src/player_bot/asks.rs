//! What a script waits for the player to do with the controls: look about,
//! look at a thing, jump, press a button (docs/live/bots/journey.md, "What a
//! script asks for"). The waits are read as text (`campaign.waits`), and the
//! hands do each in turn until none is left.

use guest_layout::memory::GuestMemory;
use input::gamepad::{AnalogButton, Buttons, Gamepad};

type Vec3 = [f32; 3];

/// Ticks one thing is done for before the next, and the rest after each:
/// some tests want a press let go.
const HOLD: u32 = 24;
const REST: u32 = 6;
/// Ticks a thing it looks at is looked at before the next.
const STARE: u32 = 60;
/// How far off the middle of the view is still at it, in radians.
const ON: f32 = 0.02;
/// The stick for each radian off, and the least that turns.
const PULL: f32 = 60_000.0;
const LEAST: f32 = 11_000.0;
/// A standing player's eye above its feet.
const EYE: f32 = 0.62;

/// One thing asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// The right stick, this way.
    Look([i8; 2]),
    /// Turn to the object or the flag of this name.
    At(String),
    /// The left stick, forward and back.
    Move,
    Press(Press),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Analog(AnalogButton),
    Button(Buttons),
}

/// The builtins that test the controls, by what follows `player_action_test_`.
fn of_test(name: &str) -> &'static [Ask] {
    use AnalogButton as A;
    const fn analog(b: A) -> Ask {
        Ask::Press(Press::Analog(b))
    }
    const EVERY_WAY: &[Ask] = &[Ask::Look([-1, 0]), Ask::Look([1, 0]), Ask::Look([0, 1]), Ask::Look([0, -1])];
    match name {
        "look_relative_left" => const { &[Ask::Look([-1, 0])] },
        "look_relative_right" => const { &[Ask::Look([1, 0])] },
        "look_relative_up" => const { &[Ask::Look([0, 1])] },
        "look_relative_down" => const { &[Ask::Look([0, -1])] },
        "look_relative_all_directions" => EVERY_WAY,
        "move_relative_all_directions" => const { &[Ask::Move] },
        "jump" | "accept" => const { &[analog(A::A)] },
        "cancel" | "back" => const { &[analog(A::B)] },
        "action" => const { &[analog(A::X)] },
        "primary_trigger" => const { &[analog(A::RightTrigger)] },
        "grenade_trigger" => const { &[analog(A::LeftTrigger)] },
        "zoom" => const { &[Ask::Press(Press::Button(Buttons::RIGHT_THUMB))] },
        _ => &[],
    }
}

/// What the wait `text` asks for, in its order, once each. A test under a
/// `not` is a thing to leave alone.
pub(super) fn of_wait(text: &str) -> Vec<Ask> {
    let mut out: Vec<Ask> = Vec::new();
    let mut add = |ask: Ask| {
        if !out.contains(&ask) {
            out.push(ask);
        }
    };
    let mut open: Vec<&str> = Vec::new();
    let words = text.split_inclusive(['(', ')', ' ']);
    let mut head = false;
    for piece in words {
        let word = piece.trim_end_matches(['(', ')', ' ']);
        if !word.is_empty() {
            if head {
                if let Some(last) = open.last_mut() {
                    *last = word;
                }
                let refused = open.contains(&"not");
                if let Some(test) = word.strip_prefix("player_action_test_").filter(|_| !refused) {
                    of_test(test).iter().cloned().for_each(&mut add);
                }
            } else if open.last().is_some_and(|f| f.starts_with("objects_can_see_"))
                && word.parse::<f32>().is_err()
                && !open.contains(&"not")
            {
                add(Ask::At(word.trim_matches('"').to_owned()));
            }
        }
        head = piece.ends_with('(') || (head && word.is_empty());
        if piece.ends_with('(') {
            open.push("");
        } else if piece.ends_with(')') {
            open.pop();
        }
    }
    out
}

/// The hands: one ask at a time, turn about.
#[derive(Default)]
pub(super) struct Hands {
    asks: Vec<Ask>,
    turn: usize,
    since: u32,
    /// Which way up on the stick looks up: a level may ask for the other.
    down: bool,
    off: Option<f32>,
}

impl Hands {
    pub(super) fn asked(&mut self, asks: Vec<Ask>) {
        if asks != self.asks {
            self.asks = asks;
        }
    }

    pub(super) fn busy(&self) -> bool {
        !self.asks.is_empty()
    }

    /// Puts what is asked for on `pad`. `aim` is the way the player looks,
    /// `at` its feet, and `find` where a named thing is.
    pub(super) fn put(
        &mut self,
        tick: u32,
        at: Vec3,
        aim: Vec3,
        pad: &mut Gamepad,
        find: impl Fn(&str) -> Option<Vec3>,
    ) {
        if self.asks.is_empty() {
            return;
        }
        let ask = self.asks[self.turn % self.asks.len()].clone();
        let long = if matches!(ask, Ask::At(_)) { STARE } else { HOLD };
        let into = tick.wrapping_sub(self.since);
        if into >= long + REST {
            self.turn = (self.turn + 1) % self.asks.len();
            self.since = tick;
            self.off = None;
            return;
        }
        if into >= long {
            return;
        }
        match ask {
            Ask::Look([x, y]) => {
                pad.thumb_rx = i16::from(x) * 20_000;
                pad.thumb_ry = i16::from(y) * 20_000;
            }
            Ask::Move => pad.thumb_ly = if into < HOLD / 2 { 24_000 } else { -24_000 },
            Ask::Press(Press::Analog(b)) => pad.analog[b.index()] = u8::MAX,
            Ask::Press(Press::Button(b)) => pad.buttons = pad.buttons | b,
            Ask::At(name) => {
                let Some(to) = find(&name) else { return };
                self.look(at, aim, to, pad);
            }
        }
    }
}

impl Hands {
    /// Turns the view towards `to`. Which way the stick tilts it up is
    /// found by trying.
    pub(super) fn look(&mut self, at: Vec3, aim: Vec3, to: Vec3, pad: &mut Gamepad) {
        let [x, y] = off_by([at[0], at[1], at[2] + EYE], aim, to);
        if self.off.is_some_and(|was| y.abs() > was + 0.01) {
            self.down = !self.down;
        }
        self.off = Some(y.abs());
        pad.thumb_rx = pull(-x);
        pad.thumb_ry = pull(if self.down { -y } else { y });
    }
}

/// How far `to` is from the way `aim` looks out of `eye`: to the left, and up.
fn off_by(eye: Vec3, aim: Vec3, to: Vec3) -> [f32; 2] {
    let way: Vec3 = std::array::from_fn(|i| to[i] - eye[i]);
    let angles = |v: Vec3| (v[1].atan2(v[0]), v[2].atan2(v[0].hypot(v[1])));
    let ((yaw, pitch), (has, up)) = (angles(way), angles(aim));
    let turn = std::f32::consts::TAU;
    let left = (yaw - has + turn * 1.5).rem_euclid(turn) - turn / 2.0;
    [left, pitch - up]
}

fn pull(off: f32) -> i16 {
    if off.abs() < ON {
        return 0;
    }
    let much = (off.abs() * PULL).clamp(LEAST, 32_000.0);
    (much * off.signum()) as i16
}

/// Where the placed object `name` stands now, if it is there.
pub(super) fn object(m: &dyn GuestMemory, name: &str) -> Option<Vec3> {
    let index = agent::sim::possess::name_index(m, name).ok()?;
    let handle = agent::sim::possess::named_handle(m, index).ok()?;
    let handle = guest_layout::DatumHandle::from_raw(handle)?;
    let (_, body) = guest_layout::view::objects::get(m, handle).ok()??;
    guest_layout::Object::at(body.addr).bound_center(m).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_says_what_the_hands_do() {
        let looks = "(sleep_until (and (player_action_test_look_relative_left) (player_action_test_look_relative_right)) 1)";
        assert_eq!(of_wait(looks), [Ask::Look([-1, 0]), Ask::Look([1, 0])]);
        let panel = "(sleep_until (or (not test_center_panel) (objects_can_see_object (player0) looking_panel_center 5)) 1)";
        assert_eq!(of_wait(panel), [Ask::At("looking_panel_center".into())]);
        assert_eq!(of_wait("(sleep_until (not (player_action_test_accept)) 1)"), []);
        assert_eq!(
            of_wait("(sleep_until (player_action_test_action) 1)"),
            [Ask::Press(Press::Analog(AnalogButton::X))]
        );
        assert_eq!(of_wait("(sleep_until (< 0 test_looking_cycle) 1)"), []);
    }

    #[test]
    fn the_hands_take_turns_and_let_go() {
        let mut hands = Hands::default();
        hands.asked(vec![Ask::Look([-1, 0]), Ask::Press(Press::Analog(AnalogButton::A))]);
        let mut seen = Vec::new();
        for tick in 0..2 * (HOLD + REST) + 1 {
            let mut pad = Gamepad::default();
            hands.put(tick, [0.0; 3], [1.0, 0.0, 0.0], &mut pad, |_| None);
            seen.push((pad.thumb_rx < 0, pad.analog(AnalogButton::A) > 0));
        }
        assert!(seen.contains(&(true, false)) && seen.contains(&(false, true)) && seen.contains(&(false, false)));
        assert!(!seen.contains(&(true, true)));
    }

    #[test]
    fn it_turns_to_the_thing_the_short_way() {
        let mut hands = Hands::default();
        hands.asked(vec![Ask::At("panel".into())]);
        let mut pad = Gamepad::default();
        // To its left and above: the stick goes left and up.
        hands.put(0, [0.0; 3], [1.0, 0.0, 0.0], &mut pad, |_| Some([1.0, 1.0, 2.0]));
        assert!(pad.thumb_rx < 0 && pad.thumb_ry > 0, "{pad:?}");
    }
}
