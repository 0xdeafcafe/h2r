//! What moves on the page (docs/apps/studio/design/hud-ui.md, "Moments"): the
//! moment that is picked of the screen or the HUD, how far on it is, and what
//! each of its pieces does over it. The movement of the game's menus is in
//! their tags and is changed there; that of our screens is the kit's, and
//! that of a HUD the game's code's, which has no times to read: its moments
//! are examples of the values the HUD's pieces read.

use std::rc::Rc;

use hud_edit::HudState;
use hud_edit::state::Grenade;

use crate::app::App;
use crate::app::pieces::{Front, id_of};
use crate::app::screen_kit::ui_kit::animation::{Phase, TICKS_PER_SECOND, Transition};
use crate::app::screen_kit::ui_kit::preview::motion::{self, Going, Moves, Place, Round, WHOLE};
use crate::app::ui_screens::ingame::SHARED_MAP;
use crate::app::ui_screens::moments::Stand;

/// Something that happens to a screen or a HUD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Open,
    Close,
    /// Another row is picked.
    Pick,
    /// A row is pressed: the screen gives way to the next.
    Press,
    /// The next one is gone and it is back.
    Back,
    /// Nothing is pressed.
    Wait,
    ShieldDown,
    LowShield,
    PickUp,
    Reload,
    Damage,
}

const MENU: [Moment; 6] = [Moment::Open, Moment::Close, Moment::Pick, Moment::Press, Moment::Back, Moment::Wait];
const HUD: [Moment; 5] = [Moment::ShieldDown, Moment::LowShield, Moment::PickUp, Moment::Reload, Moment::Damage];

impl Moment {
    /// Those that `front` has.
    pub fn of(front: &Front) -> &'static [Self] {
        match front {
            Front::Menu(_) | Front::Ours(_) => &MENU,
            Front::Hud(_) => &HUD,
            Front::Package(_) | Front::Parts => &[],
        }
    }

    /// The word the calls use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Close => "close",
            Self::Pick => "picked",
            Self::Press => "pressed",
            Self::Back => "back",
            Self::Wait => "waiting",
            Self::ShieldDown => "shield-down",
            Self::LowShield => "low-shield",
            Self::PickUp => "pick-up",
            Self::Reload => "reload",
            Self::Damage => "damage",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        MENU.into_iter().chain(HUD).find(|m| m.key() == key)
    }

    /// What it is called, and what it is.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Open => ("Open", "The screen comes in"),
            Self::Close => ("Close", "The screen goes away"),
            Self::Pick => ("Picked", "Another row of the list is picked"),
            Self::Press => ("Pressed", "A row is pressed, and the screen gives way to the next"),
            Self::Back => ("Come back", "The next screen is gone, and this one is there again"),
            Self::Wait => ("Waiting", "It is there, and nothing is pressed"),
            Self::ShieldDown => ("Shield down", "The shield goes, and fills again"),
            Self::LowShield => ("Low shield", "The shield is nearly gone"),
            Self::PickUp => ("Pick up", "A grenade of each kind and rounds are picked up"),
            Self::Reload => ("Reload", "An empty weapon is loaded"),
            Self::Damage => ("Damage", "Two hits, the second through the shield"),
        }
    }

    fn going(self) -> Option<Going> {
        Some(match self {
            Self::Open => Going::Open,
            Self::Close => Going::Close,
            Self::Pick => Going::Pick,
            Self::Press => Going::Leave,
            Self::Back => Going::Return,
            Self::Wait => Going::Wait,
            _ => return None,
        })
    }

    /// At its end everything is as it is at rest.
    fn ends_at_rest(self) -> bool {
        !matches!(self, Self::Close | Self::Press | Self::LowShield | Self::Damage)
    }
}

/// How fast it can go by.
pub const SPEEDS: [(f32, &str); 4] = [(0.25, "0.25x"), (0.5, "0.5x"), (1.0, "1x"), (2.0, "2x")];

/// The moment, and how far on it is.
pub struct Playing {
    /// The one that is picked. One the screen does not have is its first.
    moment: Moment,
    /// Seconds from its start.
    pub at: f32,
    /// It goes on by itself.
    pub on: bool,
    /// The picture shows it. Off, everything is at rest.
    pub shows: bool,
    /// It starts over each time it ends.
    pub round: bool,
    pub speed: f32,
    /// The part of it that is played, if not all of it.
    pub range: Option<[f32; 2]>,
    /// The one line that moves, if only one does.
    pub alone: Option<String>,
    kept: Option<(Of, Rc<Motion>)>,
}

impl Default for Playing {
    fn default() -> Self {
        Self { moment: Moment::Open, at: 0.0, on: false, shows: false, round: false, speed: 1.0, range: None, alone: None, kept: None }
    }
}

/// What a [`Motion`] is of.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    front: Front,
    moment: Moment,
    rev: u64,
    /// Opening a map can unlock the same picture without redrawing it.
    map: Option<String>,
}

impl Playing {
    pub fn moment(&self, front: &Front) -> Option<Moment> {
        let all = Moment::of(front);
        all.iter().find(|m| **m == self.moment).or(all.first()).copied()
    }

    /// Back to rest.
    pub fn rest(&mut self) {
        (self.at, self.on, self.shows) = (0.0, false, false);
    }

    /// Shows it `at` seconds in, and holds it there.
    pub fn hold(&mut self, at: f32) {
        (self.at, self.on, self.shows) = (at.max(0.0), false, true);
    }

    pub fn pick(&mut self, moment: Moment) {
        if self.moment != moment {
            self.moment = moment;
            (self.range, self.alone) = (None, None);
            if self.on {
                self.at = 0.0;
            } else {
                self.rest();
            }
        }
    }

    /// Plays `moment` from its start, once.
    pub(super) fn start(&mut self, moment: Moment) {
        self.moment = moment;
        (self.range, self.alone, self.at) = (None, None, 0.0);
        (self.on, self.shows) = (true, true);
    }

    fn ends(&self, length: f32) -> [f32; 2] {
        self.range.map_or([0.0, length], |[from, to]| [from.min(length), to.min(length)])
    }

    /// Plays it, or holds it where it is.
    pub fn toggle(&mut self, length: f32) {
        let [from, to] = self.ends(length);
        if !self.on && (self.at >= to || self.at < from) {
            self.at = from;
        }
        self.on = !self.on;
        self.shows = true;
    }

    /// Goes on by `dt` seconds. Once it is over it starts again, is at rest,
    /// or stays as it ended where that is not how it is at rest.
    /// `walks` plays it once whatever is asked for.
    pub fn advance(&mut self, dt: f32, length: f32, moment: Moment, walks: bool) {
        if !self.on {
            return;
        }
        let [from, to] = self.ends(length);
        self.at += dt * self.speed;
        if self.at < to {
            return;
        }
        if (self.round && !walks) || moment == Moment::Wait {
            self.at = from + (self.at - from) % (to - from).max(0.001);
        } else if moment.ends_at_rest() && self.range.is_none() {
            self.rest();
        } else {
            (self.at, self.on) = (to, false);
        }
    }
}

/// A key of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// Its place in the track.
    pub n: usize,
    /// Seconds from the start of the moment.
    pub at: f32,
    /// How much shows, 0 to 1, and how far right and up it is moved.
    pub alpha: f32,
    pub shift: [f32; 2],
}

/// What one piece does over a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// The piece as the page knows it, `list.0.lit` and `list.0.rest` for the
    /// rows of a list, or `value:16` for a value of a HUD.
    pub id: String,
    pub name: String,
    pub does: String,
    /// Under the line before it: a piece of the HUD that reads that value.
    pub under: bool,
    pub from: f32,
    pub to: f32,
    pub keys: Vec<Key>,
    /// Its value over time, 0 to 1.
    pub curve: Vec<[f32; 2]>,
    /// The value at the top of the curve.
    pub top: String,
    /// The track of the tag it plays, and how long that is there.
    pub place: Option<Place>,
    pub period_ms: f32,
    /// How many of the lines play the same track.
    pub shared: usize,
}

/// What everything does over a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    /// In seconds.
    pub length: f32,
    pub lines: Vec<Line>,
    /// Why nothing moves, where nothing does.
    pub still: Option<String>,
    /// Why nothing of it can be changed, if nothing can.
    pub fixed: Option<String>,
    /// Where this screen can be edited. Shared screens need a level of the user's choice.
    pub(crate) open_map: Option<String>,
    moves: Vec<Moves>,
}

/// A value of a HUD that a moment changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Shield,
    Health,
    Frags,
    Plasmas,
    Rounds,
}

impl What {
    /// The number the pieces read it by (`hud_edit::state::input_name`).
    fn input(self) -> u8 {
        match self {
            Self::Shield => 16,
            Self::Health => 17,
            Self::Frags => 20,
            Self::Plasmas => 21,
            Self::Rounds => 0x36,
        }
    }

    /// What it is called, and what is at the top of its curve.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Shield => ("Shield", "100%"),
            Self::Health => ("Health", "100%"),
            Self::Frags => ("Frag grenades", "4"),
            Self::Plasmas => ("Plasma grenades", "4"),
            Self::Rounds => ("Rounds loaded", "full"),
        }
    }

    fn set(self, state: &mut HudState, to: f32) {
        // One set by hand is in the way.
        state.inputs.remove(&self.input());
        let count = (to * 4.0).round() as u8;
        match self {
            Self::Shield => state.shield = to,
            Self::Health => state.body = to,
            Self::Frags => (state.frags, state.grenade) = (count, Grenade::Frag),
            Self::Plasmas => state.plasmas = count,
            Self::Rounds => state.rounds_loaded = (to * f32::from(state.magazine)).round() as u16,
        }
    }
}

/// A value over a moment: times and values, 0 to 1.
type Course = (What, &'static [[f32; 2]]);

/// The example of a moment of a HUD: how long it is, and its values.
fn example(moment: Moment) -> (f32, &'static [Course]) {
    match moment {
        Moment::ShieldDown => (3.5, &[(What::Shield, &[[0.0, 1.0], [0.3, 1.0], [0.8, 0.0], [2.2, 0.0], [3.5, 1.0]])]),
        Moment::LowShield => (2.5, &[(What::Shield, &[[0.0, 1.0], [0.2, 1.0], [0.6, 0.2], [2.5, 0.2]])]),
        Moment::PickUp => (
            1.8,
            &[
                (What::Frags, &[[0.0, 0.25], [0.4, 0.25], [0.4, 0.5], [1.8, 0.5]]),
                (What::Plasmas, &[[0.0, 0.0], [0.8, 0.0], [0.8, 0.25], [1.8, 0.25]]),
                (What::Rounds, &[[0.0, 0.5], [1.2, 0.5], [1.2, 1.0], [1.8, 1.0]]),
            ],
        ),
        Moment::Reload => (2.0, &[(What::Rounds, &[[0.0, 0.0], [1.4, 0.0], [1.4, 1.0], [2.0, 1.0]])]),
        Moment::Damage => (
            2.0,
            &[
                (What::Shield, &[[0.0, 1.0], [0.2, 1.0], [0.25, 0.4], [1.0, 0.4], [1.05, 0.0], [2.0, 0.0]]),
                (What::Health, &[[0.0, 1.0], [1.05, 1.0], [1.1, 0.6], [2.0, 0.6]]),
            ],
        ),
        _ => (0.0, &[]),
    }
}

/// The height of `curve` at `at`. Of two at one time it is the later.
fn height(curve: &[[f32; 2]], at: f32) -> f32 {
    let next = curve.iter().position(|[t, _]| *t > at);
    match next {
        Some(0) => curve[0][1],
        Some(n) => {
            let ([t0, v0], [t1, v1]) = (curve[n - 1], curve[n]);
            v0 + (v1 - v0) * (at - t0) / (t1 - t0).max(f32::EPSILON)
        }
        None => curve.last().map_or(0.0, |[_, v]| *v),
    }
}

/// The part of `curve` over which it is not still.
fn changes(curve: &[[f32; 2]]) -> [f32; 2] {
    let moving = || curve.windows(2).filter(|w| w[0][1] != w[1][1]);
    [moving().next().map_or(0.0, |w| w[0][0]), moving().last().map_or(0.0, |w| w[1][0])]
}

/// A piece of a HUD: its id, its name and the inputs it reads.
type Read = (String, String, [u8; 4]);

fn of_hud(moment: Moment, reads: &[Read]) -> Motion {
    let (length, courses) = example(moment);
    let mut lines = Vec::new();
    for (what, curve) in courses {
        let (name, top) = what.words();
        let [from, to] = changes(curve);
        let input = what.input();
        let readers: Vec<_> = reads.iter().filter(|(_, _, inputs)| inputs.contains(&input)).collect();
        let does = match readers.len() {
            0 => "No piece of this HUD reads it".to_owned(),
            1 => "One piece of the HUD reads it".to_owned(),
            n => format!("{n} pieces of the HUD read it"),
        };
        let value = Line { id: format!("value:{input}"), name: name.to_owned(), does, from, to, curve: curve.to_vec(), top: top.to_owned(), ..Line::default() };
        lines.push(value);
        lines.extend(readers.into_iter().map(|(id, name, _)| Line { id: id.clone(), name: name.clone(), does: "It follows the value over it".to_owned(), under: true, from, to, ..Line::default() }));
    }
    let fixed = "The game's code moves a HUD, and no tag holds its times. This is an example of the values its pieces read".to_owned();
    Motion { length, lines, fixed: Some(fixed), ..Motion::default() }
}

/// A line of a track of the game's.
fn of_track(m: &Moves, name: String, shared: usize) -> Line {
    let mut keys: Vec<Key> = m.keys.iter().enumerate().map(|(n, k)| Key { n, at: m.time(n) / 1000.0, alpha: k.alpha, shift: [k.offset[0], k.offset[1]] }).collect();
    let mut curve: Vec<[f32; 2]> = keys.iter().map(|k| [k.at, k.alpha.clamp(0.0, 1.0)]).collect();
    curve.sort_by(|a, b| a[0].total_cmp(&b[0]));
    if m.round == Round::ThereAndBack {
        let turn = (m.delay + m.period) / 1000.0;
        let back: Vec<[f32; 2]> = curve.iter().rev().skip(1).map(|[t, v]| [2.0 * turn - t, *v]).collect();
        curve.extend(back);
    }
    keys.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut does = match m.round {
        Round::Once if m.backwards => "It plays its track from the end".to_owned(),
        Round::Once => "It plays its track once".to_owned(),
        Round::Again => "It plays its track again and again".to_owned(),
        Round::ThereAndBack => "It plays its track there and back".to_owned(),
    };
    if m.delay > 0.0 {
        does += &format!(", after {:.0} ms", m.delay);
    }
    if shared > 1 {
        does += &format!(". {} more on this screen play the same track, so a change moves them too", shared - 1);
    }
    Line {
        id: m.piece.clone(),
        name,
        does,
        from: m.delay / 1000.0,
        to: m.end() / 1000.0,
        keys,
        curve,
        top: "100%".to_owned(),
        place: Some(m.place),
        period_ms: m.period,
        shared,
        ..Line::default()
    }
}

/// A line of a part of ours, which shows `alphas` a tick after another.
fn of_ticks(id: String, name: String, alphas: &[u8]) -> Line {
    let curve: Vec<[f32; 2]> = alphas.iter().enumerate().map(|(n, a)| [n as f32 / TICKS_PER_SECOND as f32, f32::from(*a) / 255.0]).collect();
    let [from, to] = changes(&curve);
    let does = "The kit moves it, a step a tick".to_owned();
    Line { id, name, does, from, to, curve, top: "100%".to_owned(), ..Line::default() }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where everything that is picked stands now.
    pub(super) fn menus_stand(&mut self, front: &Front) -> Stand {
        let mut stand = Stand::default();
        stand.lit = self.menus_lit(front);
        let Some(moment) = self.menus.play.moment(front).filter(|_| self.menus.play.shows) else { return stand };
        let at = self.menus.play.at;
        if let (Front::Ours(_), Moment::Open | Moment::Close) = (front, moment) {
            let way = if moment == Moment::Open { Transition::Open } else { Transition::Close };
            let tick = (at * TICKS_PER_SECOND as f32 + 0.001) as u32;
            // At its last tick a screen that opens is there.
            stand.phase = if way == Transition::Open && tick >= way.ticks() { Phase::Rest } else { way.phase(tick) };
            return stand;
        }
        if let Some(motion) = self.menus_motion(front) {
            stand.poses = motion::poses(&motion.moves, at * 1000.0, self.menus.play.alone.as_deref());
        }
        stand
    }

    /// The state HUD `front` is drawn at now.
    pub(super) fn menus_hud_state(&self, front: &Front) -> HudState {
        let mut state = self.hud.state.clone();
        let Some(moment) = self.menus.play.moment(front).filter(|_| self.menus.play.shows) else { return state };
        let alone = self.menus.play.alone.as_deref();
        for (what, curve) in example(moment).1 {
            if alone.is_none_or(|id| id == format!("value:{}", what.input())) {
                what.set(&mut state, height(curve, self.menus.play.at));
            }
        }
        state
    }

    /// What everything of `front`, which is picked, does over the moment that
    /// is. Nothing while it is still being read.
    pub fn menus_motion(&mut self, front: &Front) -> Option<Rc<Motion>> {
        let moment = self.menus.play.moment(front)?;
        let rev = match front {
            Front::Hud(name) => self.menus_hud_rev(name),
            _ => self.ui_screens.shot()?.rev,
        };
        let of = Of { front: front.clone(), moment, rev, map: self.loaded_map().map(str::to_owned) };
        if let Some((at, motion)) = &self.menus.play.kept
            && *at == of
        {
            return Some(motion.clone());
        }
        let made = Rc::new(match front {
            Front::Hud(name) => of_hud(moment, &self.menus_hud_reads(name)?),
            _ => self.menus_moves(front, moment)?,
        });
        self.menus.play.kept = Some((of, made.clone()));
        Some(made)
    }

    fn menus_hud_reads(&mut self, name: &str) -> Option<Vec<Read>> {
        let read = self.menus_hud_with(name, |session| {
            let hud = session.hud().ok_or("It is not open")?;
            let named = |w: &hud_edit::Widget| if w.name.is_empty() { id_of(w.key).replace(':', " ") } else { w.name.clone() };
            Ok(hud.widgets.iter().map(|w| (id_of(w.key), named(w), w.inputs())).collect::<Vec<Read>>())
        })?;
        Some(read.unwrap_or_default())
    }

    fn menus_moves(&mut self, front: &Front, moment: Moment) -> Option<Motion> {
        let ours = matches!(front, Front::Ours(_));
        let names: Vec<(String, String)> = self.pieces(front).map(|all| all.iter().map(|p| (p.id.clone(), p.name.clone())).collect()).unwrap_or_default();
        let name = |id: &str| -> String {
            let of = |id: &str| names.iter().find(|(at, _)| at == id).map(|(_, name)| name.clone());
            match id.rsplit_once('.') {
                _ if id == WHOLE => "The whole screen".to_owned(),
                Some((row, "lit")) if row.starts_with("list.") => "The row picked".to_owned(),
                Some((list, "rest")) if list.starts_with("list.") => "The other rows".to_owned(),
                Some((row, "lit")) => format!("{}, its highlight", of(row).unwrap_or_else(|| row.to_owned())),
                _ => of(id).or_else(|| of(&format!("{id}.label"))).unwrap_or_else(|| id.replace('.', " ")),
            }
        };
        if ours && matches!(moment, Moment::Open | Moment::Close) {
            let way = if moment == Moment::Open { Transition::Open } else { Transition::Close };
            let parts = self.ui_screens.sampled(way)?;
            let lines = parts.into_iter().map(|(id, alphas)| of_ticks(id.clone(), name(&id), &alphas)).filter(|l| l.to > l.from).collect::<Vec<_>>();
            let still = lines.is_empty().then(|| "Its file turns the movement off".to_owned());
            let fixed = "The kit's code sets these times for every screen of ours. A screen's file has only the style of it".to_owned();
            return Some(Motion { length: way.ticks() as f32 / TICKS_PER_SECOND as f32, lines, still, fixed: Some(fixed), ..Motion::default() });
        }
        let moves = match self.ui_screens.moves(moment.going()?)? {
            Ok(moves) => moves,
            Err(why) => return Some(Motion { still: Some(why), length: 1.0, ..Motion::default() }),
        };
        let shared = |m: &Moves| moves.iter().filter(|other| other.place == m.place).count();
        let lines: Vec<Line> = moves.iter().map(|m| of_track(m, name(&m.piece), shared(m))).collect();
        let still = lines.is_empty().then(|| {
            match (ours, moment) {
                (true, Moment::Press | Moment::Back) => "A screen of ours closes for the next, and opens when it is back",
                (true, _) => "Nothing of a screen of ours moves then",
                (false, Moment::Pick) => "It has no list whose rows move as one is picked",
                (false, _) => "Its tag gives no piece a movement for this",
            }
            .to_owned()
        });
        let length = lines.iter().map(|l| l.to).fold(0.0, f32::max);
        let mut motion = Motion { length: if length > 0.0 { length } else { 1.0 }, lines, still, moves, ..Motion::default() };
        if let Front::Menu(tag) = front {
            self.menus_track_access(tag, &mut motion);
        } else {
            motion.fixed = Some("Its rows move as the list skin of the game does. Change that on one of the game's screens".to_owned());
        }
        Some(motion)
    }

    /// The disc supplies the preview even when its map isn't open for editing.
    pub(crate) fn menus_track_access(&mut self, tag: &str, motion: &mut Motion) {
        if self.ui_tracks_off().is_none() {
            return;
        }
        let map = self.ui_screens.map_of(tag);
        let why = if map == SHARED_MAP {
            motion.open_map = Some(map);
            "Each level has its own copy of this animation."
        } else if self.loaded_map().is_none_or(|open| !open.eq_ignore_ascii_case(&map)) {
            motion.open_map = Some(map);
            "Open the map to edit this animation."
        } else if !self.tags.is_open() {
            "The map's tags couldn't be read. You can still preview the animation."
        } else {
            "This screen is missing from the open map. You can still preview the animation."
        };
        motion.fixed = Some(why.to_owned());
    }

    /// The moment goes on by `dt` seconds, and the walk with it.
    pub(crate) fn menus_advance(&mut self, dt: f32) {
        self.menus_walk_on(dt);
        if !self.menus.play.on {
            return;
        }
        let Some(front) = self.menus_picked() else { return self.menus.play.rest() };
        let Some(moment) = self.menus.play.moment(&front) else { return self.menus.play.rest() };
        if let Some(motion) = self.menus_motion(&front) {
            let walks = self.menus.walk.on;
            // Where nothing moves there is nothing to wait for.
            let dt = if walks && motion.still.is_some() { 1.0e6 } else { dt };
            self.menus.play.advance(dt, motion.length, moment, walks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_at_rest_stays_as_it_ended_or_starts_again() {
        let mut p = Playing::default();
        assert!(!p.shows, "nothing moves until it is played");
        p.toggle(1.0);
        p.advance(0.4, 1.0, Moment::Open, false);
        assert!(p.on && p.shows && p.at == 0.4);
        p.advance(1.0, 1.0, Moment::Open, false);
        assert!(!p.on && !p.shows, "it is open");

        p.pick(Moment::Close);
        p.toggle(1.0);
        p.advance(2.0, 1.0, Moment::Close, false);
        assert!(!p.on && p.shows && p.at == 1.0, "it is gone");
        p.toggle(1.0);
        assert_eq!(p.at, 0.0, "played again from its start");

        p.round = true;
        p.speed = 2.0;
        p.advance(0.75, 1.0, Moment::Close, false);
        assert!(p.on && (p.at - 0.5).abs() < 1e-5);
    }

    #[test]
    fn a_part_of_it_is_played_alone() {
        let mut p = Playing { range: Some([0.2, 0.6]), ..Playing::default() };
        p.toggle(1.0);
        assert_eq!(p.at, 0.2);
        p.advance(1.0, 1.0, Moment::Open, false);
        assert!(!p.on && p.shows && p.at == 0.6);
        p.pick(Moment::Wait);
        assert_eq!((p.range, p.shows), (None, false));
    }

    #[test]
    fn a_value_goes_from_time_to_time_and_jumps_where_two_are_at_one() {
        let curve = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [2.0, 0.5]];
        assert_eq!([0.0, 0.9, 1.0, 1.5, 9.0].map(|t| height(&curve, t)), [0.0, 0.0, 1.0, 0.75, 0.5]);
        assert_eq!(changes(&curve), [1.0, 2.0]);
        assert_eq!(changes(&[[0.0, 1.0], [1.0, 1.0]]), [0.0, 0.0]);
    }

    #[test]
    fn every_moment_of_a_hud_has_an_example_that_changes_something() {
        for moment in HUD {
            let (length, courses) = example(moment);
            assert!(length > 0.0 && !courses.is_empty(), "{moment:?}");
            for (what, curve) in courses {
                let [from, to] = changes(curve);
                assert!(from < to || curve.windows(2).any(|w| w[0][1] != w[1][1]), "{moment:?} {what:?}");
                assert_eq!(curve.last().map(|[t, _]| *t), Some(length), "{moment:?} {what:?}");
                let mut state = HudState::default();
                state.inputs.insert(what.input(), 0.9);
                what.set(&mut state, 0.5);
                assert!((state.input(what.input()).0 - if matches!(what, What::Frags | What::Plasmas) { 2.0 } else { 0.5 }).abs() < 0.02, "{what:?}");
            }
        }
    }

    #[test]
    fn a_piece_of_a_hud_stands_under_the_value_it_reads() {
        let reads = vec![("bitmap:0".to_owned(), "Meter".to_owned(), [16, 0, 0, 0]), ("text:1".to_owned(), "Rounds".to_owned(), [0x36, 0, 0, 0])];
        let motion = of_hud(Moment::ShieldDown, &reads);
        let lines: Vec<(&str, bool)> = motion.lines.iter().map(|l| (l.id.as_str(), l.under)).collect();
        assert_eq!(lines, [("value:16", false), ("bitmap:0", true)]);
        assert!(motion.fixed.is_some());
    }

    #[test]
    fn the_calls_name_every_moment() {
        for moment in MENU.into_iter().chain(HUD) {
            assert_eq!(Moment::from_key(moment.key()), Some(moment));
        }
    }
}
