//! The monitor's HUD (docs/extensions/forge/forge-firefight-ui.md, "The monitor HUD"):
//! what the Forge monitor shows of its tool, as kit elements the game's own
//! HUD draws.
//!
//! - `forge.prompt`: the prompt line ([`Kind::Prompt`]), the one action A
//!   does ([`prompt_text`]): "Press (A) to pick up Beacon", "Press (X) for
//!   the object menu"; while a held thing is being turned, the value that
//!   is changing ("Heading 45").
//! - `forge.notice`: a notification ([`Kind::Message`]), sent once each,
//!   not published: a refusal, Saved, Loaded.
//! - `forge.teach`: the training box ([`Kind::Training`]): the first time a
//!   state is reached ([`Teach`]).
//! - `forge.budget.pill`, `.pill.end`, `.count`, `.meter`: a pill in the
//!   grenade row's first place with the objects left to place on it and the
//!   battery strip under it with the share used; the four flash the time
//!   warning from [`FLASH_FROM`].
//! - `forge.tool`: the tool's name, capitals, top right.
//! - `forge.rebuild.pill`, `.pill.end`, `.count`: the grenade row's second
//!   place, the edits Rebuild map has still to apply; hidden at 0.
//! - `forge.enemies.pill`, `.pill.end`, `.count`: the grenade row's third
//!   place, the enemies left while a wave test's wave is on
//!   (docs/extensions/forge/forge-firefight-ui.md, "The Firefight HUD", while
//!   editing); hidden with no test.
//! - `forge.nav.target`, `forge.nav.from`, `forge.nav.monitor.1` and `.2`:
//!   the game's navpoints ([`Kind::Navpoint`](crate::model::Kind::Navpoint)), with the distance in metres
//!   as their number ([`Marks`]): the held, aimed or link's second end, the
//!   link's first end, and the nearest two other monitors.
//! - `forge.gizmo.x`, `.y`, `.z`: world marks of [`Shape::Segment`](crate::world::Shape::Segment) in the
//!   axis colours ([`Style::Axis`]), from the held or aimed thing's origin
//!   along each axis; the runtime gives their poses ([`gizmo_pose`]).
//!
//! The reticle is not here: the monitor has none until a retail weapon's
//! reticle widget is chosen from the disc census (a text at the screen's
//! centre is in the retail reticle's reserved rectangle).
//!
//! A button is the font's glyph, read from the pad's table: [`Buttons`] is
//! what the game fills from `forge_controls::bindings::BINDINGS`, so no
//! string here names a button ([`Buttons::sample`] is the preview's, and
//! the game's test holds it to the table).
//!
//! [`View`] is what the HUD shows; the game (`game::forge_hud`) makes it
//! from the session each tick, so `forge.status` and the HUD agree.

use crate::model::{Describe, Hud, Pulse, Style, Value, Values};
use crate::world::{AXES, Pose, Vec3};

use super::firefight::{COUNT_MAX, PILL_STEP};
use super::superbounce::distance_text;

pub const NAME: &str = "forge";

pub const PROMPT: &str = "forge.prompt";
pub const NOTICE: &str = "forge.notice";
pub const TEACH: &str = "forge.teach";
pub const BUDGET_PILL: &str = "forge.budget.pill";
pub const BUDGET_END: &str = "forge.budget.pill.end";
pub const BUDGET_COUNT: &str = "forge.budget.count";
pub const BUDGET_METER: &str = "forge.budget.meter";
pub const TOOL: &str = "forge.tool";
pub const REBUILD_PILL: &str = "forge.rebuild.pill";
pub const REBUILD_END: &str = "forge.rebuild.pill.end";
pub const REBUILD_COUNT: &str = "forge.rebuild.count";
pub const ENEMIES_PILL: &str = "forge.enemies.pill";
pub const ENEMIES_END: &str = "forge.enemies.pill.end";
pub const ENEMIES_COUNT: &str = "forge.enemies.count";
pub const NAV_TARGET: &str = "forge.nav.target";
pub const NAV_FROM: &str = "forge.nav.from";
/// How many other monitors have a navpoint: the game's list has four slots
/// (`hud_kit::NAV_SLOTS`), and the target and the link's first end take two.
pub const MONITORS: usize = 2;
pub const NAV_MONITORS: [&str; MONITORS] = ["forge.nav.monitor.1", "forge.nav.monitor.2"];
/// The gizmo's segments, X, Y and Z.
pub const GIZMO: [&str; AXES as usize] = ["forge.gizmo.x", "forge.gizmo.y", "forge.gizmo.z"];

/// The elements' ids, in draw order.
pub const IDS: [&str; 21] = [
    PROMPT,
    NOTICE,
    TEACH,
    BUDGET_PILL,
    BUDGET_END,
    BUDGET_COUNT,
    BUDGET_METER,
    TOOL,
    REBUILD_PILL,
    REBUILD_END,
    REBUILD_COUNT,
    ENEMIES_PILL,
    ENEMIES_END,
    ENEMIES_COUNT,
    NAV_TARGET,
    NAV_FROM,
    NAV_MONITORS[0],
    NAV_MONITORS[1],
    GIZMO[0],
    GIZMO[1],
    GIZMO[2],
];

/// The widest budget count: the objects left, four digits (the LCD font has
/// no slash). More shows as [`BUDGET_COUNT_MAX`].
pub const BUDGET_LONGEST: &str = "9999";
pub const BUDGET_COUNT_MAX: u32 = 9999;
/// The rebuild count's widest: two digits, as a grenade count.
pub const REBUILD_LONGEST: &str = "99";
/// The widest tool name.
pub const TOOL_LONGEST: &str = "VOLUMES";
/// The widest navpoint number: whole metres, three digits.
pub const NAV_LONGEST: &str = "999";
/// The widest notice.
pub const NOTICE_LONGEST: &str = "Item spawners are full (100) in this map.";

/// The strip's top below the pill's: the pill's 19 rows and 2 more.
pub const METER_DOWN: i16 = 21;
/// The budget used from which the pill and strip flash the time warning
/// (docs/extensions/forge/forge-design.md: from 90%).
pub const FLASH_FROM: f32 = 0.9;
/// The widest name a prompt carries; a longer one is left out whole (no
/// text is cut with "...").
pub const NAME_MAX: usize = 24;
/// The widest prompt: the longest verb and a name of [`NAME_MAX`] units.
pub const PROMPT_LONGEST: &str = "Press \u{e100} to start a link from Assault Rifle Ammo Crate";
/// The widest teaching text, two lines.
pub const TEACH_LONGEST: &str =
    "Hold \u{e107} and use the right stick\nto turn what you are holding.";
/// The most pending edits the rebuild pill shows.
pub const REBUILD_COUNT_MAX: u32 = COUNT_MAX as u32;

/// The first step of the pill in the grenade row to the second: the
/// rebuild pill's place, as the Firefight HUD's second pill.
pub const REBUILD_STEP: i16 = PILL_STEP;
/// The first pill to the third: the enemies pill's place, after the
/// budget and the rebuild pills.
pub const ENEMIES_STEP: i16 = 2 * PILL_STEP;
/// The enemies count's widest: two digits, as the Firefight HUD's.
pub const ENEMIES_LONGEST: &str = super::firefight::COUNT_LONGEST;

/// The tool the monitor holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Objects,
    Links,
    Nav,
    /// Aims at ground markers only.
    Ai,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Objects, Tool::Links, Tool::Nav, Tool::Ai];

    /// The name in the HUD's top right.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Objects => "OBJECTS",
            Tool::Links => "LINKS",
            Tool::Nav => "NAV",
            Tool::Ai => "AI",
        }
    }

    /// What the tool's hand can be doing.
    pub fn hands(self) -> &'static [Hand] {
        match self {
            Tool::Objects => &[Hand::Idle, Hand::Aimed, Hand::Placing, Hand::Holding],
            Tool::Links => &[Hand::Idle, Hand::Aimed, Hand::Linking],
            Tool::Nav => &[Hand::Idle],
            Tool::Ai => &[Hand::Idle, Hand::Aimed, Hand::Placing, Hand::Holding],
        }
    }
}

/// What the monitor's hand is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    /// Nothing aimed at.
    Idle,
    /// A thing aimed at.
    Aimed,
    /// A new object held from the object menu.
    Placing,
    /// A placed thing picked up.
    Holding,
    /// The Links tool has a link's first end.
    Linking,
}

/// One control as the prompt names it: the font's glyph, and whether it is
/// held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cue {
    /// The glyph's code point (docs/platform/input/button-icons.md).
    pub glyph: char,
    /// The control is held, not pressed.
    pub hold: bool,
}

impl Cue {
    /// "Press (A)" or "Hold (Y)".
    pub fn press(self) -> String {
        format!(
            "{} {}",
            if self.hold { "Hold" } else { "Press" },
            self.glyph
        )
    }
}

/// The controls the HUD names, each from the pad's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buttons {
    /// Pick up, drop or place.
    pub accept: Cue,
    /// The object menu or Properties.
    pub objects: Cue,
    /// Delete.
    pub delete: Cue,
    /// Moves a held object: turns it with the right stick.
    pub turn: Cue,
    /// The Forge menu.
    pub menu: Cue,
}

impl Buttons {
    /// Halo 3's layout as the table has it (the preview's; the game's test
    /// holds this to `BINDINGS`).
    pub fn sample() -> Buttons {
        let press = |glyph| Cue { glyph, hold: false };
        Buttons {
            accept: press('\u{e100}'),
            objects: press('\u{e102}'),
            delete: Cue {
                glyph: '\u{e103}',
                hold: true,
            },
            turn: Cue {
                glyph: '\u{e107}',
                hold: true,
            },
            menu: press('\u{e10d}'),
        }
    }
}

/// A first-use hint: the training box, shown the first time its state is
/// reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teach {
    /// Aimed at a thing: hold Y to delete it.
    Delete,
    /// Holding a thing: hold RT to turn it.
    Turn,
    /// Nothing aimed at: Back's menu.
    Menu,
}

impl Teach {
    pub const ALL: [Teach; 3] = [Teach::Delete, Teach::Turn, Teach::Menu];

    /// The state that shows it: a hand and, for each, the tool's.
    pub fn of(tool: Tool, hand: Hand) -> Option<Teach> {
        match (tool, hand) {
            (Tool::Objects, Hand::Aimed) => Some(Teach::Delete),
            (Tool::Objects, Hand::Placing | Hand::Holding) => Some(Teach::Turn),
            (Tool::Objects, Hand::Idle) => Some(Teach::Menu),
            _ => None,
        }
    }

    /// The box's text: two lines at most.
    pub fn text(self, b: &Buttons) -> String {
        match self {
            Teach::Delete => {
                format!(
                    "{} to delete\nthe thing you are aiming at.",
                    b.delete.press()
                )
            }
            Teach::Turn => {
                format!(
                    "{} and use the right stick\nto turn what you are holding.",
                    b.turn.press()
                )
            }
            Teach::Menu => format!("{} for the Forge menu.", b.menu.press()),
        }
    }
}

/// The world marks the HUD shows: which navpoints and the gizmo are up. The
/// points and poses are the runtime's (`Handle::navpoint_at`,
/// `Handle::world_mark`); a navpoint's number is its distance from the
/// monitor, in whole metres.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// The held, aimed or link's second end.
    pub target: Option<u32>,
    /// The link's first end.
    pub from: Option<u32>,
    /// The nearest other monitors, nearest first.
    pub monitors: [Option<u32>; MONITORS],
    /// The gizmo is up.
    pub gizmo: bool,
}

/// How long the preview's gizmo arms are, world units.
pub const SAMPLE_ARM: f32 = 0.5;

/// The pose of a gizmo segment from `origin` to `end`.
pub fn gizmo_pose(origin: Vec3, end: Vec3) -> Pose {
    Pose::at(origin, [0.0, 0.0]).to(end)
}

/// What the HUD shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The monitor is up. Off, nothing shows.
    pub monitor: bool,
    pub tool: Tool,
    pub hand: Hand,
    /// What the hand has: the thing aimed at, held or being placed; in the
    /// Links tool, the thing aimed at. Empty with none.
    pub target: String,
    /// The objects placed and the most the map holds.
    pub used: u32,
    pub limit: u32,
    /// Edits that reach the game only through Rebuild map.
    pub rebuild: u32,
    /// The enemies left while a wave test's wave is on; none with no test
    /// or between waves.
    pub enemies: Option<u16>,
    /// The value a held thing is being changed by, as the prompt says it.
    pub changing: Option<String>,
    /// The hint to show now, if the state has one that was not shown yet.
    pub teach: Option<Teach>,
    /// The navpoints and the gizmo.
    pub marks: Marks,
}

impl Default for View {
    fn default() -> View {
        View {
            monitor: false,
            tool: Tool::Objects,
            hand: Hand::Idle,
            target: String::new(),
            used: 0,
            limit: 0,
            rebuild: 0,
            enemies: None,
            changing: None,
            teach: None,
            marks: Marks::default(),
        }
    }
}

impl View {
    /// The objects left to place.
    pub fn left(&self) -> u32 {
        self.limit.saturating_sub(self.used)
    }

    /// The share of the budget used, 0 to 1; a map with none to give is
    /// full.
    pub fn share(&self) -> f32 {
        if self.limit == 0 {
            1.0
        } else {
            (self.used as f32 / self.limit as f32).clamp(0.0, 1.0)
        }
    }
}

/// `verb` and the name of what it is done to, when there is one the line
/// holds whole.
fn with_name(verb: String, name: &str) -> String {
    let units = name.encode_utf16().count();
    if name.is_empty() || units > NAME_MAX || name.contains(['\n', '\r']) {
        verb
    } else {
        format!("{verb} {name}")
    }
}

/// The prompt line for `v`: the one action A does, or the value being
/// changed. Never empty: every state of every tool has one.
pub fn prompt_text(v: &View, b: &Buttons) -> String {
    let a = b.accept.press();
    if let Some(c) = v
        .changing
        .as_ref()
        .filter(|c| !c.is_empty() && matches!(v.hand, Hand::Placing | Hand::Holding))
    {
        return c.clone();
    }
    match (v.tool, v.hand) {
        (Tool::Objects | Tool::Ai, Hand::Aimed) => with_name(format!("{a} to pick up"), &v.target),
        (Tool::Objects | Tool::Ai, Hand::Placing) => with_name(format!("{a} to place"), &v.target),
        (Tool::Objects | Tool::Ai, Hand::Holding) => with_name(format!("{a} to drop"), &v.target),
        (Tool::Objects | Tool::Ai, _) => format!("{} for the object menu", b.objects.press()),
        (Tool::Links, Hand::Aimed) => with_name(format!("{a} to start a link from"), &v.target),
        (Tool::Links, Hand::Linking) if v.target.is_empty() => "Aim at the thing to link to".into(),
        (Tool::Links, Hand::Linking) => with_name(format!("{a} to link to"), &v.target),
        (Tool::Links, _) => "Aim at a thing to link".into(),
        (Tool::Nav, _) => format!("{a} to generate the nav"),
    }
}

/// The elements' pieces hidden: no monitor.
pub fn hidden() -> Values {
    let mut out = Values::default();
    for id in IDS {
        out.set(id, Value::hidden());
    }
    out
}

/// A count as a pill shows it, at most `most`.
pub fn count_text(n: u32, most: u32) -> String {
    n.min(most).to_string()
}

/// The values for `v`. The notice is hidden: a notification is sent, not
/// published.
pub fn values(v: &View, b: &Buttons) -> Values {
    let mut out = hidden();
    if !v.monitor {
        return out;
    }
    out.set(PROMPT, Value::text(prompt_text(v, b)));
    if let Some(t) = v.teach {
        out.set(TEACH, Value::text(t.text(b)));
    }
    out.set(TOOL, Value::text(v.tool.name()));
    let flash = if v.share() >= FLASH_FROM {
        Style::Flash(Pulse::TimeWarning)
    } else {
        Style::Normal
    };
    out.set(BUDGET_PILL, Value::shown().styled(flash));
    out.set(BUDGET_END, Value::shown().styled(flash));
    out.set(
        BUDGET_COUNT,
        Value::text(count_text(v.left(), BUDGET_COUNT_MAX)).styled(flash),
    );
    out.set(BUDGET_METER, Value::fill(v.share()).styled(flash));
    if v.rebuild > 0 {
        out.set(REBUILD_PILL, Value::shown());
        out.set(REBUILD_END, Value::shown());
        out.set(
            REBUILD_COUNT,
            Value::text(count_text(v.rebuild, REBUILD_COUNT_MAX)),
        );
    }
    if let Some(n) = v.enemies {
        out.set(ENEMIES_PILL, Value::shown());
        out.set(ENEMIES_END, Value::shown());
        out.set(
            ENEMIES_COUNT,
            Value::text(count_text(u32::from(n), u32::from(COUNT_MAX))),
        );
    }
    let nav =
        |m: Option<u32>| m.map_or_else(Value::hidden, |m| Value::text(distance_text(m as f32)));
    out.set(NAV_TARGET, nav(v.marks.target));
    out.set(NAV_FROM, nav(v.marks.from));
    for (id, m) in NAV_MONITORS.into_iter().zip(v.marks.monitors) {
        out.set(id, nav(m));
    }
    for (axis, id) in GIZMO.into_iter().enumerate() {
        if v.marks.gizmo {
            out.set(id, Value::shown().styled(Style::Axis(axis as u8)));
        }
    }
    out
}

/// The elements, in draw order ([`IDS`]).
pub fn hud() -> Hud {
    crate::data::builtin(NAME)
}

/// The named states: each tool's hands, the value being changed, each hint,
/// the budget near and at its end, rebuilds pending, the widest, and the
/// monitor off.
pub fn views() -> Vec<(&'static str, View)> {
    let base = View {
        monitor: true,
        tool: Tool::Objects,
        hand: Hand::Idle,
        target: String::new(),
        used: 12,
        limit: 80,
        rebuild: 0,
        enemies: None,
        changing: None,
        teach: None,
        marks: Marks::default(),
    };
    let with = |f: &dyn Fn(&mut View)| {
        let mut v = base.clone();
        f(&mut v);
        v
    };
    let named = |v: &mut View, hand: Hand| {
        v.hand = hand;
        v.target = "Beacon".into();
    };
    vec![
        ("idle", base.clone()),
        (
            "aimed",
            with(&|v| {
                named(v, Hand::Aimed);
                v.marks.target = Some(12);
                v.marks.gizmo = true;
            }),
        ),
        (
            "placing",
            with(&|v| {
                named(v, Hand::Placing);
                v.marks.target = Some(4);
                v.marks.gizmo = true;
            }),
        ),
        (
            "holding",
            with(&|v| {
                named(v, Hand::Holding);
                v.marks.target = Some(4);
                v.marks.gizmo = true;
            }),
        ),
        (
            "turning",
            with(&|v| {
                named(v, Hand::Holding);
                v.changing = Some("Heading 45".into());
                v.marks.target = Some(4);
                v.marks.gizmo = true;
            }),
        ),
        (
            "monitors",
            with(&|v| v.marks.monitors = [Some(23), Some(87)]),
        ),
        (
            "links-idle",
            with(&|v| {
                v.tool = Tool::Links;
            }),
        ),
        (
            "links-aimed",
            with(&|v| {
                v.tool = Tool::Links;
                named(v, Hand::Aimed);
                v.target = "Teleporter sender 2".into();
                v.marks.target = Some(14);
            }),
        ),
        (
            "linking",
            with(&|v| {
                v.tool = Tool::Links;
                v.hand = Hand::Linking;
                v.marks.from = Some(14);
            }),
        ),
        (
            "linking-target",
            with(&|v| {
                v.tool = Tool::Links;
                v.hand = Hand::Linking;
                v.target = "Teleporter receiver 5".into();
                v.marks.from = Some(14);
                v.marks.target = Some(60);
                v.marks.monitors = [Some(23), Some(87)];
            }),
        ),
        (
            "teach-delete",
            with(&|v| {
                named(v, Hand::Aimed);
                v.teach = Teach::of(v.tool, v.hand);
            }),
        ),
        (
            "teach-turn",
            with(&|v| {
                named(v, Hand::Holding);
                v.teach = Teach::of(v.tool, v.hand);
            }),
        ),
        ("teach-menu", with(&|v| v.teach = Teach::of(v.tool, v.hand))),
        ("refused", base.clone()),
        ("budget-low", with(&|v| v.used = 72)),
        ("budget-full", with(&|v| v.used = 80)),
        ("rebuild", with(&|v| v.rebuild = 2)),
        // A wave test's wave is on: the enemies left.
        (
            "testing",
            with(&|v| {
                v.rebuild = 2;
                v.enemies = Some(7);
            }),
        ),
        (
            "widest",
            with(&|v| {
                named(v, Hand::Aimed);
                v.target = "Assault Rifle Ammo Crate".into();
                v.used = 1;
                v.limit = u32::MAX;
                v.rebuild = u32::MAX;
                v.enemies = Some(u16::MAX);
                v.marks = Marks {
                    target: Some(u32::MAX),
                    from: Some(u32::MAX),
                    monitors: [Some(u32::MAX); MONITORS],
                    gizmo: true,
                };
            }),
        ),
        (
            "links-widest",
            with(&|v| {
                v.tool = Tool::Links;
                named(v, Hand::Aimed);
                v.target = "Assault Rifle Ammo Crate".into();
            }),
        ),
        ("off", View::default()),
    ]
}

/// The sample notice a state's preview shows: a refusal.
fn sample_notice(state: &str) -> Option<&'static str> {
    match state {
        "refused" | "widest" => Some(NOTICE_LONGEST),
        "budget-full" => Some("The object budget is full."),
        _ => None,
    }
}

/// The HUD's description.
pub struct Forge;

impl Describe for Forge {
    fn hud(&self) -> Hud {
        hud()
    }

    fn states(&self) -> Vec<(&'static str, Values)> {
        let b = Buttons::sample();
        views()
            .into_iter()
            .map(|(name, v)| {
                let mut out = values(&v, &b);
                if let Some(t) = sample_notice(name) {
                    out.set(NOTICE, Value::text(t));
                }
                (name, out)
            })
            .collect()
    }

    /// The gizmo's sample poses: half a unit from the origin along each
    /// axis, in the states that show it.
    fn world(&self, state: &str) -> Vec<(&'static str, Pose)> {
        views()
            .into_iter()
            .find(|(n, _)| *n == state)
            .filter(|(_, v)| v.marks.gizmo)
            .map(|_| {
                GIZMO
                    .into_iter()
                    .enumerate()
                    .map(|(axis, id)| {
                        let mut end = [0.0; 3];
                        end[axis] = SAMPLE_ARM;
                        (id, gizmo_pose([0.0; 3], end))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The monitor's pills and meter remain in split screen. The tool name
    /// occupies the top right in fullscreen only.
    fn partial_modes(&self) -> &'static [crate::Mode] {
        &[crate::Mode::Half, crate::Mode::Quarter]
    }

    fn multiplayer_only(&self) -> Option<&'static str> {
        Some("Forge runs on multiplayer maps; a campaign player HUD may have no grenade row")
    }

    /// A monitor is no biped: never with the superbounce HUDs. Nothing
    /// placed of the Firefight HUD meets it: in a wave test the monitor
    /// sees only Firefight's banner and notes, the game's channels, and
    /// its own pill counts the enemies. It shows with the Forge readout,
    /// whose rows are clear of its places.
    fn never_with(&self) -> &'static [&'static str] {
        &[
            super::superbounce::NAME,
            super::superbounce_readout::NAME,
            super::firefight::NAME,
        ]
    }

    /// Shown only in the monitor, whose retail widgets are off but the
    /// motion tracker: its pills take the grenade row's first place.
    fn monitor(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Origin, banner_fault, message_fault};
    use crate::world::Shape;

    fn units(s: &str) -> usize {
        s.encode_utf16().count()
    }

    fn shown(v: &Values, id: &str) -> Option<String> {
        v.get(id).filter(|x| x.shown).map(|x| x.text.clone())
    }

    /// Every state of every tool has exactly one prompt, within the
    /// element's longest, with the button as the glyph and none written in
    /// the string.
    #[test]
    fn every_tool_state_has_one_prompt() {
        let b = Buttons::sample();
        for tool in Tool::ALL {
            for &hand in tool.hands() {
                for target in ["", "Beacon", "Assault Rifle Ammo Crate"] {
                    let v = View {
                        monitor: true,
                        tool,
                        hand,
                        target: target.into(),
                        used: 3,
                        limit: 10,
                        ..View::default()
                    };
                    let text = prompt_text(&v, &b);
                    assert!(!text.is_empty(), "{tool:?} {hand:?} {target:?}");
                    assert!(!text.contains('\n'), "{text}");
                    assert!(units(&text) <= units(PROMPT_LONGEST), "{text}");
                    // One prompt: the one element, shown.
                    let out = values(&v, &b);
                    assert_eq!(shown(&out, PROMPT).as_deref(), Some(text.as_str()));
                    // The button is a glyph from the table, not a letter.
                    if text.starts_with("Press") || text.starts_with("Hold") {
                        let g = text.chars().find(|c| *c >= '\u{e000}').unwrap();
                        assert!(('\u{e100}'..='\u{e111}').contains(&g), "{text}");
                    }
                }
            }
        }
    }

    /// The copy, state by state, as the design has it.
    #[test]
    fn the_prompts_read_as_the_game_does() {
        let b = Buttons::sample();
        let of = |tool, hand, target: &str, changing: Option<&str>| {
            prompt_text(
                &View {
                    monitor: true,
                    tool,
                    hand,
                    target: target.into(),
                    changing: changing.map(Into::into),
                    ..View::default()
                },
                &b,
            )
        };
        use Hand::*;
        use Tool::*;
        assert_eq!(
            of(Objects, Idle, "", None),
            "Press \u{e102} for the object menu"
        );
        assert_eq!(
            of(Objects, Aimed, "Beacon", None),
            "Press \u{e100} to pick up Beacon"
        );
        assert_eq!(
            of(Objects, Placing, "Beacon", None),
            "Press \u{e100} to place Beacon"
        );
        assert_eq!(
            of(Objects, Holding, "Beacon", None),
            "Press \u{e100} to drop Beacon"
        );
        // A hold being turned says the value that changes.
        assert_eq!(
            of(Objects, Holding, "Beacon", Some("Heading 45")),
            "Heading 45"
        );
        // A value changing with nothing in the hand is not the prompt.
        assert_eq!(
            of(Objects, Aimed, "Beacon", Some("Heading 45")),
            "Press \u{e100} to pick up Beacon"
        );
        // A name too long for the line is left out whole.
        let long = "Assault Rifle Ammo Cache Crate";
        assert_eq!(of(Objects, Aimed, long, None), "Press \u{e100} to pick up");
        assert_eq!(
            of(Links, Aimed, "Gate", None),
            "Press \u{e100} to start a link from Gate"
        );
        assert_eq!(of(Links, Linking, "", None), "Aim at the thing to link to");
        assert_eq!(
            of(Links, Linking, "Lift", None),
            "Press \u{e100} to link to Lift"
        );
        assert_eq!(of(Links, Idle, "", None), "Aim at a thing to link");
    }

    /// A cue names its glyph and whether it is held.
    #[test]
    fn a_cue_says_press_or_hold() {
        let b = Buttons::sample();
        assert_eq!(b.accept.press(), "Press \u{e100}");
        assert_eq!(b.delete.press(), "Hold \u{e103}");
        assert_eq!(b.turn.press(), "Hold \u{e107}");
    }

    /// The pill counts what is left, the strip what is used, both flash
    /// from 90%, and the rebuild pill shows only with edits pending.
    #[test]
    fn the_budget_and_the_rebuilds_follow_the_view() {
        let b = Buttons::sample();
        let mut v = View {
            monitor: true,
            used: 12,
            limit: 80,
            ..View::default()
        };
        let out = values(&v, &b);
        assert_eq!(shown(&out, BUDGET_COUNT).as_deref(), Some("68"));
        assert_eq!(out.get(BUDGET_METER).unwrap().fill, 12.0 / 80.0);
        for id in [BUDGET_PILL, BUDGET_END, BUDGET_COUNT, BUDGET_METER] {
            assert_eq!(out.get(id).unwrap().style, Style::Normal, "{id}");
        }
        for id in [REBUILD_PILL, REBUILD_END, REBUILD_COUNT] {
            assert!(!out.get(id).unwrap().shown, "{id}: nothing pending");
        }
        v.used = 72;
        let low = values(&v, &b);
        for id in [BUDGET_PILL, BUDGET_END, BUDGET_COUNT, BUDGET_METER] {
            assert_eq!(
                low.get(id).unwrap().style,
                Style::Flash(Pulse::TimeWarning),
                "{id}"
            );
        }
        v.used = 71;
        assert_eq!(
            values(&v, &b).get(BUDGET_METER).unwrap().style,
            Style::Normal,
            "71 of 80 is under 90%"
        );
        v.used = 90;
        let over = values(&v, &b);
        assert_eq!(shown(&over, BUDGET_COUNT).as_deref(), Some("0"));
        assert_eq!(over.get(BUDGET_METER).unwrap().fill, 1.0);
        v.limit = 0;
        v.used = 0;
        assert_eq!(values(&v, &b).get(BUDGET_METER).unwrap().fill, 1.0);
        v.rebuild = 2;
        let pending = values(&v, &b);
        assert_eq!(shown(&pending, REBUILD_COUNT).as_deref(), Some("2"));
        assert!(pending.get(REBUILD_PILL).unwrap().shown);
        v.rebuild = 500;
        assert_eq!(shown(&values(&v, &b), REBUILD_COUNT).as_deref(), Some("99"));
        v.limit = u32::MAX;
        assert_eq!(
            shown(&values(&v, &b), BUDGET_COUNT).as_deref(),
            Some("9999")
        );
    }

    /// A navpoint's number is its distance in whole metres, one for each
    /// mark; the gizmo is three segments, each in its axis' colour.
    #[test]
    fn the_marks_follow_the_view() {
        let b = Buttons::sample();
        let mut v = View {
            monitor: true,
            ..View::default()
        };
        let none = values(&v, &b);
        for id in NAV_MONITORS
            .into_iter()
            .chain([NAV_TARGET, NAV_FROM])
            .chain(GIZMO)
        {
            assert!(!none.get(id).unwrap().shown, "{id}: nothing marked");
        }
        v.marks = Marks {
            target: Some(12),
            from: Some(1500),
            monitors: [Some(23), None],
            gizmo: true,
        };
        let out = values(&v, &b);
        assert_eq!(shown(&out, NAV_TARGET).as_deref(), Some("12"));
        assert_eq!(shown(&out, NAV_FROM).as_deref(), Some("999"), "clamped");
        assert_eq!(shown(&out, NAV_MONITORS[0]).as_deref(), Some("23"));
        assert_eq!(shown(&out, NAV_MONITORS[1]), None);
        for (axis, id) in GIZMO.into_iter().enumerate() {
            let x = out.get(id).unwrap();
            assert!(x.shown, "{id}");
            assert_eq!(x.style, Style::Axis(axis as u8), "{id}");
        }
        // With the monitor off none of them shows.
        v.monitor = false;
        assert_eq!(values(&v, &b), hidden());
    }

    /// The gizmo's samples are the three segments in every state that shows
    /// it, and none in the others; the HUD's marks are the kit's kinds.
    #[test]
    fn the_gizmo_is_three_segments_in_the_states_that_show_it() {
        let h = hud();
        for (name, v) in views() {
            let poses = Forge.world(name);
            if v.marks.gizmo {
                assert_eq!(poses.len(), 3, "{name}");
                for (i, (id, pose)) in poses.iter().enumerate() {
                    assert_eq!(*id, GIZMO[i]);
                    assert_eq!(h.element(id).unwrap().kind.world(), Some(Shape::Segment));
                    assert_eq!(pose.fault(), None);
                    assert!(pose.to.is_some());
                }
            } else {
                assert!(poses.is_empty(), "{name}");
            }
        }
        for id in NAV_MONITORS.into_iter().chain([NAV_TARGET, NAV_FROM]) {
            assert!(matches!(
                h.element(id).unwrap().kind,
                crate::model::Kind::Navpoint { .. }
            ));
        }
    }

    /// With the monitor off nothing shows and the layout is the same.
    #[test]
    fn the_monitor_off_shows_nothing() {
        let b = Buttons::sample();
        let off = values(&View::default(), &b);
        for (id, v) in &off.0 {
            assert!(!v.shown, "{id}");
        }
        assert_eq!(off, hidden());
        assert!(!off.get(TOOL).unwrap().shown);
    }

    /// Each hint is two lines at most, its lines within the widest, and one
    /// state has one.
    #[test]
    fn each_hint_fits_the_training_box() {
        let b = Buttons::sample();
        let widest = TEACH_LONGEST.lines().map(units).max().unwrap();
        for t in Teach::ALL {
            let text = t.text(&b);
            assert!(text.lines().count() <= 2, "{text}");
            for line in text.lines() {
                assert!(units(line) <= widest, "{line}");
            }
            // The state that has it is the one that says it.
            assert!(
                Tool::ALL
                    .iter()
                    .flat_map(|t| t.hands().iter().map(|h| (*t, *h)))
                    .any(|(tool, hand)| Teach::of(tool, hand) == Some(t)),
                "{t:?}"
            );
        }
        assert_eq!(Teach::of(Tool::Links, Hand::Aimed), None);
    }

    /// The notices and the banner-sized words the sheet shows are lines the
    /// game keeps whole.
    #[test]
    fn the_notices_are_one_line() {
        for t in [
            NOTICE_LONGEST,
            "The object budget is full.",
            "Fine movement on",
            "Saved Courtyard.",
        ] {
            assert_eq!(message_fault(t), None, "{t}");
        }
        assert_eq!(banner_fault("OBJECTS"), None);
        assert!(units(TOOL_LONGEST) >= units(Tool::Objects.name()));
        assert!(units(TOOL_LONGEST) >= units(Tool::Links.name()));
    }

    /// The layout is one in every state, the YAML's, and the pills are the
    /// grenade row's first place and the one after, a kit pill's width and
    /// the gap apart.
    #[test]
    fn the_pills_are_the_grenade_rows_first_places() {
        let h = hud();
        assert_eq!(h.problems(), Vec::<String>::new());
        assert_eq!(h.elements.iter().map(|e| e.id).collect::<Vec<_>>(), IDS);
        assert!(h.uses_grenade_row() && h.has_text());
        let at = |id: &str| {
            let p = h.element(id).unwrap().at;
            assert_eq!(p.full, p.half.unwrap(), "{id}");
            assert_eq!(p.full, p.quarter.unwrap(), "{id}");
            (p.origin, p.full)
        };
        let (pill, count) = (Origin::NextGrenadePill, Origin::NextGrenadeCount);
        assert_eq!(at(BUDGET_PILL), (pill, (0, 0)));
        assert_eq!(at(BUDGET_END), (pill, (20, 0)));
        assert_eq!(at(BUDGET_COUNT), (count, (2, 2)));
        assert_eq!(h.element(BUDGET_END).unwrap().over, Some(BUDGET_COUNT));
        for &mode in Forge.partial_modes() {
            let omitted: Vec<_> = h.elements.iter()
                .filter(|e| !e.kind.is_channel() && e.at.offset(mode).is_none())
                .map(|e| e.id).collect();
            assert_eq!(omitted, [TOOL]);
        }
        assert_eq!(at(BUDGET_METER), (pill, (0, METER_DOWN)));
        assert_eq!(at(REBUILD_PILL), (pill, (REBUILD_STEP, 0)));
        assert_eq!(at(REBUILD_END), (pill, (REBUILD_STEP + 20, 0)));
        assert_eq!(at(REBUILD_COUNT), (count, (REBUILD_STEP, 0)));
        assert_eq!(h.element(BUDGET_COUNT).unwrap().over, Some(BUDGET_PILL));
        assert_eq!(h.element(REBUILD_COUNT).unwrap().over, Some(REBUILD_PILL));
        for id in [PROMPT, NOTICE, TEACH] {
            assert!(h.element(id).unwrap().kind.is_channel(), "{id}");
        }
        for (name, v) in Forge.states() {
            assert_eq!(v.layout_problems(&h), Vec::<String>::new(), "{name}");
        }
        assert_eq!(hidden().layout_problems(&h), Vec::<String>::new());
        assert!(Forge.multiplayer_only().is_some());
        for other in [
            super::super::superbounce::NAME,
            super::super::firefight::NAME,
        ] {
            assert!(Forge.never_with().contains(&other), "{other}");
        }
        assert!(
            !Forge
                .never_with()
                .contains(&super::super::forge_readout::NAME),
            "the monitor shows the readout"
        );
    }

    /// The enemies pill is the grenade row's third place, after the budget
    /// and the rebuild pills, a kit pill's width and the gap on from the
    /// second; it shows only while a test's wave is on, at most 99.
    #[test]
    fn the_enemies_pill_takes_the_grenade_rows_third_place() {
        let h = hud();
        let at = |id: &str| {
            let p = h.element(id).unwrap().at;
            assert_eq!(p.full, p.half.unwrap(), "{id}");
            assert_eq!(p.full, p.quarter.unwrap(), "{id}");
            (p.origin, p.full)
        };
        let (pill, count) = (Origin::NextGrenadePill, Origin::NextGrenadeCount);
        assert_eq!(ENEMIES_STEP, REBUILD_STEP + PILL_STEP);
        assert_eq!(at(ENEMIES_PILL), (pill, (ENEMIES_STEP, 0)));
        assert_eq!(at(ENEMIES_END), (pill, (ENEMIES_STEP + 20, 0)));
        assert_eq!(at(ENEMIES_COUNT), (count, (ENEMIES_STEP, 0)));
        assert_eq!(h.element(ENEMIES_COUNT).unwrap().over, Some(ENEMIES_PILL));
        let b = Buttons::sample();
        let mut v = View {
            monitor: true,
            used: 3,
            limit: 10,
            ..View::default()
        };
        for id in [ENEMIES_PILL, ENEMIES_END, ENEMIES_COUNT] {
            assert!(!values(&v, &b).get(id).unwrap().shown, "{id}: no test");
        }
        v.enemies = Some(7);
        let on = values(&v, &b);
        assert_eq!(shown(&on, ENEMIES_COUNT).as_deref(), Some("7"));
        assert!(on.get(ENEMIES_PILL).unwrap().shown && on.get(ENEMIES_END).unwrap().shown);
        // The tool line keeps the tool's name in a test.
        assert_eq!(shown(&on, TOOL).as_deref(), Some("OBJECTS"));
        v.enemies = Some(300);
        assert_eq!(shown(&values(&v, &b), ENEMIES_COUNT).as_deref(), Some("99"));
        // With the monitor off nothing of the test shows.
        v.monitor = false;
        assert_eq!(values(&v, &b), hidden());
    }

    /// Every named state's prompt, in every state, is within the longest;
    /// the widest state is the widest.
    #[test]
    fn every_named_state_fits_its_longest() {
        let b = Buttons::sample();
        for (name, v) in views() {
            let out = values(&v, &b);
            if let Some(p) = shown(&out, PROMPT) {
                assert!(units(&p) <= units(PROMPT_LONGEST), "{name}: {p}");
            } else {
                assert!(!v.monitor, "{name}");
            }
            if let Some(t) = shown(&out, TEACH) {
                for line in t.lines() {
                    assert!(
                        units(line) <= TEACH_LONGEST.lines().map(units).max().unwrap(),
                        "{name}"
                    );
                }
            }
        }
    }
}
