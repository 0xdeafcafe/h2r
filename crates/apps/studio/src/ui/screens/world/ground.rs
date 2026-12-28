//! Ground: the level's own land, raised, dug, smoothed, cut and weathered
//! (docs/apps/studio/ground.md, "In the editor"). What a press does is
//! `app::terrain`'s; the pointer is `viewport::terrain_tool`'s.

use dear_imgui_rs::Ui;
use ground_edit::cave::{HEIGHTS, MAX_ROOM, MAX_ROUGH, WIDTHS};
use ground_edit::sheet::MAX_BLOCKS;
use ground_edit::{Falloff, Op, Side, Style, Symmetry};

use super::hand::Hand;
use super::land::{self, Draft};
use crate::app::App;
use crate::app::terrain::caves::{self, CaveWays, End};
use crate::app::terrain::{Halves, Roam, ShapeTool, Tally, TerrainTool, Ways};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tile::{self, Tile};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cx, Pane, Place, Status};
#[cfg(not(feature = "native"))]
use crate::web::start::Ask;

/// The pane's id.
const PANE: &str = "ground";

const TOOLS: [ShapeTool; 12] = [
    ShapeTool::Raise, ShapeTool::Dig, ShapeTool::Smooth, ShapeTool::Flatten,
    ShapeTool::Ramp, ShapeTool::Roughen, ShapeTool::Erode, ShapeTool::Copy,
    ShapeTool::PullUp, ShapeTool::Slice, ShapeTool::Mirror, ShapeTool::Lock,
];
const MORE_TOOLS: [ShapeTool; 7] = [
    ShapeTool::CutOut, ShapeTool::Cliff, ShapeTool::Hole, ShapeTool::Cave,
    ShapeTool::Land, ShapeTool::Water, ShapeTool::Edge,
];

pub(super) struct Ground {
    /// Tool, whole ground, water level and checks.
    open: [bool; 4],
    wear_options: bool,
    built_open: bool,
    water: Draft<Option<f32>>,
}

impl Default for Ground {
    fn default() -> Self {
        Self { open: [true; 4], wear_options: false, built_open: false, water: Draft::default() }
    }
}

const fn icon(tool: ShapeTool) -> Icon {
    match tool {
        ShapeTool::Raise => Icon::Raise,
        ShapeTool::Dig => Icon::Dig,
        ShapeTool::CutOut => Icon::Trench,
        ShapeTool::Cliff => Icon::Cliff,
        ShapeTool::Hole => Icon::Hole,
        ShapeTool::Cave => Icon::Cave,
        ShapeTool::Smooth => Icon::Smooth,
        ShapeTool::Flatten => Icon::Flatten,
        ShapeTool::Ramp => Icon::Ramp,
        ShapeTool::Roughen => Icon::Noise,
        ShapeTool::Erode => Icon::Erode,
        ShapeTool::Land => Icon::Land,
        ShapeTool::Copy => Icon::Clone,
        ShapeTool::PullUp => Icon::Extrude,
        ShapeTool::Slice => Icon::Slice,
        ShapeTool::Mirror => Icon::Mirror,
        ShapeTool::Water => Icon::Water,
        ShapeTool::Edge => Icon::Borders,
        ShapeTool::Lock => Icon::Lock,
    }
}

const fn does(tool: ShapeTool) -> &'static str {
    match tool {
        ShapeTool::Raise => "Raises the ground along a drag. Return raises under the pointer",
        ShapeTool::Dig => "Digs the ground along a drag. Return digs under the pointer",
        ShapeTool::CutOut => "Cuts a trench along a drag, or a pit where you press, with walls and a level floor",
        ShapeTool::Cliff => "Raises a cliff along a drag, on its left",
        ShapeTool::Hole => "Opens the ground, for a cellar or a lift to come up through",
        ShapeTool::Cave => "Digs a cave along a drag from its opening inwards, or a tunnel where it comes out again",
        ShapeTool::Smooth => "Evens out what is bumpy",
        ShapeTool::Flatten => "Brings the ground to one height, or to one slope",
        ShapeTool::Ramp => "Lays an even slope from where a drag starts to where it ends",
        ShapeTool::Roughen => "Makes even ground bumpy",
        ShapeTool::Erode => "Lets rain and falling earth wear the ground down. Return starts it under the pointer",
        ShapeTool::Land => "Makes new land under the brush, and another one each time you press there",
        ShapeTool::Copy => "Copies the ground from one place to another, turned or mirrored if you like",
        ShapeTool::PullUp => "Pulls a piece of ground straight up, or pushes it in",
        ShapeTool::Slice => "Cuts the ground along a line and moves one side of the cut",
        ShapeTool::Mirror => "Copies one half of the map onto the other",
        ShapeTool::Water => "Fills all low ground with still water, as high as you drag it",
        ShapeTool::Edge => "Makes the ground larger, with new land like the rest, or smaller",
        ShapeTool::Lock => "Keeps ground as it is, whatever the other tools do",
    }
}

/// What the next press would do.
fn hint(tool: &TerrainTool) -> String {
    const SIZE: &str = "[ and ] change the size.";
    match tool.tool {
        ShapeTool::Raise => format!("Drag or Return raises. Hold Ctrl to dig, Shift to smooth. {SIZE}"),
        ShapeTool::Dig => format!("Drag or Return digs. Hold Ctrl to raise, Shift to smooth. {SIZE}"),
        ShapeTool::CutOut => format!("Drag cuts a trench, a press cuts a pit. {SIZE}"),
        ShapeTool::Cliff => format!("Drag along the foot of the cliff: the ground on its left goes up. Hold Ctrl to drop it. {SIZE}"),
        ShapeTool::Smooth => format!("Drag smooths. {SIZE}"),
        ShapeTool::Flatten if tool.ways.level.is_some() => format!("Drag brings the ground to the height in the pane. {SIZE}"),
        ShapeTool::Flatten => format!("Drag brings the ground to the height where you press. Option and a press takes the height and slope there. {SIZE}"),
        ShapeTool::Hole => format!("Drag opens the ground. Hold Ctrl to close it again. {SIZE}"),
        ShapeTool::Cave => {
            "Drag from where one goes in to where it ends. Go back along the drag to shorten it. Hold Ctrl to fill a stretch in. [ and ] change the width.".into()
        }
        ShapeTool::Roughen => format!("Drag makes the ground bumpy. Hold Shift to smooth. {SIZE}"),
        ShapeTool::Ramp => "Drag from the foot of the ramp to its top.".into(),
        ShapeTool::Erode => format!("Click or press Return to wear down what is under the brush. Escape stops it. {SIZE}"),
        ShapeTool::Land => format!("Press to make new land under the brush. Press there again for another one. {SIZE}"),
        ShapeTool::Copy if tool.source.is_none() => format!("Press on the ground to copy. {SIZE}"),
        ShapeTool::Copy => "Drag to where the copy goes. Option and a press picks other ground.".into(),
        ShapeTool::PullUp => format!("Press on the ground and drag up, or down to push it in. {SIZE}"),
        ShapeTool::Slice => "Drag a line. The ground on its left moves.".into(),
        ShapeTool::Mirror if tool.ways.things => {
            "Drag a line through the middle. What is on its left is copied over the rest, with what stands on it.".into()
        }
        ShapeTool::Mirror => "Drag a line through the middle. What is on its left is copied over the rest.".into(),
        ShapeTool::Water if tool.sheet().is_some_and(|s| s.ground().water().is_some()) => {
            "Press anywhere and drag up or down to raise or lower the water. Hold Ctrl and press to take it away.".into()
        }
        ShapeTool::Water => "Press where the shore should be. Drag up or down to change how high the water is.".into(),
        ShapeTool::Edge => "Drag a side or a corner outwards for more ground, or inwards for less. What stands on the ground stays where it is.".into(),
        ShapeTool::Lock => format!("Drag over ground to keep. Hold Ctrl to let it go again. {SIZE}"),
    }
}

const FALLOFFS: [(Falloff, &str); 4] =
    [(Falloff::Smooth, "Round"), (Falloff::Linear, "Cone"), (Falloff::Sphere, "Dome"), (Falloff::Constant, "Straight sides")];
const SIDES: [(Side, &str); 3] = [(Side::Both, "Cut and fill"), (Side::Cut, "Only cut"), (Side::Fill, "Only fill")];
const HALVES: [(Halves, &str); 3] =
    [(Halves::EastWest, "East and west"), (Halves::NorthSouth, "North and south"), (Halves::HalfTurn, "Half a turn")];
const SYMMETRIES: [(Symmetry, &str); 2] = [(Symmetry::Mirror, "As in a mirror"), (Symmetry::HalfTurn, "Turned half round")];
const ENDS: [(End, &str); 3] = [(End::Chamber, "A chamber"), (End::Wall, "A wall of rock"), (End::Opening, "Another opening")];

const fn style(style: Style) -> &'static str {
    match style {
        Style::Hills => "Hills",
        Style::Canyon => "Canyon",
        Style::Coast => "Coast",
        Style::Mesa => "Mesa",
        Style::SnowRidges => "Snow ridges",
    }
}

/// One of `of`, by its words.
fn one<T: Copy + PartialEq, const N: usize>(ui: &Ui, id: &str, tip: Tip<'_>, of: &[(T, &str); N], value: &mut T) {
    let on = of.iter().position(|(v, _)| v == value).unwrap_or(0);
    if let Some(n) = land::choice(ui, id, tip, &of.map(|(_, words)| words), on) {
        *value = of[n].0;
    }
}

/// How the next cave is dug.
fn cave(ui: &Ui, w: &mut CaveWays) {
    let (usual, units) = (CaveWays::default(), "units");
    let tip = Tip::new("Wide", "How wide its floor is. The handle on its wall changes that afterwards");
    land::number(ui, "ground-cave-wide", tip, usual.wide, &mut w.wide, |n| n.step(0.05, 1).ends(WIDTHS).unit(units));
    let tip = Tip::new("High", "How high its roof is over its floor. The arrow at its opening changes that afterwards");
    land::number(ui, "ground-cave-high", tip, usual.high, &mut w.high, |n| n.step(0.05, 1).ends(HEIGHTS).unit(units));
    let tip = Tip::new("Deeper", "How much further down it goes than it has to for a roof. The arrow over its middle changes that afterwards");
    land::number(ui, "ground-cave-deep", tip, usual.deep, &mut w.deep, |n| n.step(0.05, 1).ends([0.0, 32.0]).unit(units));
    one(ui, "ground-cave-end", Tip::new("Ends in", "What is at its far end. It opens by itself where it comes out of a hillside"), &ENDS, &mut w.end);
    if w.end == End::Chamber {
        let tip = Tip::new("Chamber", "How far the chamber's walls are from its middle");
        land::number(ui, "ground-cave-room", tip, usual.room, &mut w.room, |n| n.step(0.05, 1).ends([1.0, MAX_ROOM]).unit(units));
    }
    let tip = Tip::new("Rock", "How uneven its walls and its roof are");
    land::number(ui, "ground-cave-rough", tip, usual.rough, &mut w.rough, |n| n.step(0.01, 2).ends([0.0, MAX_ROUGH]).unit(units));
}

/// How the tool in hand works, beyond the brush.
fn options(ui: &Ui, tool: ShapeTool, w: &mut Ways, here: f32) {
    let usual = Ways::default();
    let units = "units";
    if tool.brushes() {
        one(ui, "ground-shape", Tip::new("Shape", "How the brush falls off from its middle to its edge"), &FALLOFFS, &mut w.falloff);
    }
    match tool {
        ShapeTool::Raise | ShapeTool::Dig => {
            let tip = Tip::new("Stop at", "The height a stroke does not go past");
            land::optional(ui, "ground-stop", tip, "No limit", here, &mut w.stop_at, |n| n.step(0.05, 1).unit(units));
        }
        ShapeTool::Flatten => {
            let tip = Tip::new("To", "The height the ground is brought to");
            land::optional(ui, "ground-level", tip, "Where I press", here, &mut w.level, |n| n.step(0.05, 1).unit(units));
            let tip = Tip::new("Angle", "How steep it leaves the ground: 0 is level. The arrow on its rim changes that afterwards");
            land::number(ui, "ground-angle", tip, usual.angle, &mut w.angle, |n| n.step(0.5, 0).ends([0.0, 75.0]).unit("\u{b0}"));
            if w.angle > 0.0 {
                let tip = Tip::new("Rises to", "The way the slope goes up: 0 is east, 90 north");
                land::number(ui, "ground-way", tip, usual.way, &mut w.way, |n| n.step(1.0, 0).ends([-180.0, 180.0]).unit("\u{b0}"));
            }
            one(ui, "ground-side", Tip::new("Does", "Takes away what is above, fills what is below, or both"), &SIDES, &mut w.side);
        }
        ShapeTool::Ramp => {
            one(ui, "ground-side", Tip::new("Does", "Takes away what is above, fills what is below, or both"), &SIDES, &mut w.side);
        }
        ShapeTool::Roughen => {
            let tip = Tip::new("Bumps", "How far across the largest bumps are");
            land::number(ui, "ground-bump", tip, usual.bump, &mut w.bump, |n| n.ends([0.5, 32.0]).unit(units));
            let was = w.ridged.then_some("off");
            let put_back = land::property(ui, "ground-ridged", Tip::new("Crests", "Bumps with sharp tops, as rock has"), was, |_| {
                button::check(ui, "ground-ridged", &Tip::new("Sharp", "Bumps with sharp tops, as rock has"), &mut w.ridged, false, None);
            });
            w.ridged &= !put_back;
        }
        ShapeTool::Erode => weather(ui, w, ["ground-tool-rain", "ground-tool-settle"]),
        ShapeTool::Land => land_ways(ui, w, ["ground-tool-style", "ground-tool-seed", "ground-tool-rise"]),
        ShapeTool::CutOut => {
            let tip = Tip::new("Deep", "How far down it goes. The arrow in it changes that afterwards");
            land::number(ui, "ground-depth", tip, usual.depth, &mut w.depth, |n| n.step(0.05, 1).ends([0.1, 32.0]).unit(units));
            wall(ui, w);
            let does = "Its floor is level, from where the drag starts. Off, it is as deep under the ground all along";
            let was = (!w.floor).then_some("on");
            let put_back = land::property(ui, "ground-floor", Tip::new("Floor", does), was, |_| {
                button::check(ui, "ground-floor", &Tip::new("Level", does), &mut w.floor, false, None);
            });
            w.floor |= put_back;
        }
        ShapeTool::Cliff => {
            let tip = Tip::new("High", "How far up the cliff goes. The arrow on it changes that afterwards");
            land::number(ui, "ground-cliff", tip, usual.cliff, &mut w.cliff, |n| n.step(0.05, 1).ends([0.1, 32.0]).unit(units));
            wall(ui, w);
            let tip = Tip::new("Ragged", "How far its edge wanders off the line you draw");
            land::number(ui, "ground-ragged", tip, usual.ragged, &mut w.ragged, |n| n.step(0.02, 1).ends([0.0, 8.0]).unit(units));
        }
        ShapeTool::PullUp => {
            wall(ui, w);
            unticked(ui, "ground-flat", Tip::new("Top", "The top is level, not the shape of the ground it came from"), "Level", &mut w.flat);
        }
        ShapeTool::Slice => {
            let tip = Tip::new("Move by", "How far up the left of the line goes, or down below 0");
            land::number(ui, "ground-shift", tip, usual.shift, &mut w.shift, |n| n.step(0.05, 1).ends([-32.0, 32.0]).unit(units));
            wall(ui, w);
            let tip = Tip::new("Reach", "How far from the line the move eases out");
            land::optional(ui, "ground-reach", tip, "The whole side", 16.0, &mut w.reach, |n| n.ends([1.0, 256.0]).unit(units));
        }
        ShapeTool::Mirror => {
            one(ui, "ground-symmetry", Tip::new("Copies", "How the other half is turned"), &SYMMETRIES, &mut w.symmetry);
            let tip = Tip::new("Blend", "How wide the two halves run into each other along the line");
            land::number(ui, "ground-seam", tip, usual.seam, &mut w.seam, |n| n.ends([0.0, 32.0]).unit(units));
            let does = "Weapons, vehicles, starts, goals, scenery, plants, flocks, water and buildings go onto the other half too, in place of what stands there";
            ticked(ui, "ground-things", Tip::new("Takes along", does), "What stands there", &mut w.things);
            if w.things {
                let does = "What is red's on the one half is blue's on the other";
                ticked(ui, "ground-swap", Tip::new("Teams", does), "Red and blue change over", &mut w.swap);
                let does = "Trigger volumes go too, in place of those there. Scripts know them by name or number: the copies are other ones";
                unticked(ui, "ground-volumes", Tip::new("Volumes", does), "Trigger volumes too", &mut w.volumes);
                let does = "Squads go too, with their starting and firing positions, in place of those there. Scripts still order only the first ones";
                unticked(ui, "ground-squads", Tip::new("Squads", does), "Squads too", &mut w.squads);
            }
        }
        ShapeTool::Copy => {
            let tip = Tip::new("Turn", "How far round the copy is turned. The blue handle on its rim turns it too");
            land::number(ui, "ground-turn", tip, usual.turn, &mut w.turn, |n| n.step(1.0, 0).ends([-180.0, 180.0]).unit("\u{b0}"));
            let does = "The copy is turned over, left to right, as in a mirror";
            unticked(ui, "ground-flip", Tip::new("Mirrored", does), "Turned over", &mut w.flip);
            let tip = Tip::new("Larger", "How many times the size of the ground it came from");
            land::number(ui, "ground-scale", tip, usual.scale, &mut w.scale, |n| n.step(0.02, 2).ends([0.25, 4.0]).unit("x"));
            let tip = Tip::new("Taller", "How many times as high. Below 0 a hill lands as a hollow");
            land::optional(ui, "ground-taller", tip, "As it is larger", 1.0, &mut w.taller, |n| n.step(0.02, 2).ends([-4.0, 4.0]).unit("x"));
        }
        ShapeTool::Water => land::say(ui, Level::Info, "The ground at the shore turns to sand by itself, where the ground has a look"),
        ShapeTool::Hole => land::say(ui, Level::Info, "Whoever falls through a hole leaves the level: build something under it. Cave digs one with its rock"),
        ShapeTool::Cave => cave(ui, &mut w.cave),
        ShapeTool::Edge => land::say(ui, Level::Info, "The middle of the map moves with one side of it: Mirror as I go keeps it, and moves the other side as far"),
        ShapeTool::Smooth | ShapeTool::Lock => {}
    }
    if !matches!(tool, ShapeTool::Mirror | ShapeTool::Slice | ShapeTool::Erode | ShapeTool::Land | ShapeTool::Water) {
        let label = "Mirror as I go";
        let does = "Does the same on the other side of the map";
        let mut mirrored = w.halves != Halves::One;
        if land::tick(ui, "ground-mirror-as-i-go", label, "", does, &mut mirrored) {
            w.halves = if mirrored { Halves::EastWest } else { Halves::One };
        }
        if mirrored {
            one(ui, "ground-halves", Tip::new("Across", "How another stroke is made on the other side"), &HALVES, &mut w.halves);
        }
    }
}

/// Something that is on till it is taken off.
fn ticked(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, on: &mut bool) {
    let does = tip.does;
    let put_back = land::property(ui, id, tip, (!*on).then_some("on"), |_| {
        button::check(ui, id, &Tip::new(words, does), on, false, None);
    });
    *on |= put_back;
}

/// Something that is off till it is ticked.
fn unticked(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, on: &mut bool) {
    let does = tip.does;
    let put_back = land::property(ui, id, tip, on.then_some("off"), |_| {
        button::check(ui, id, &Tip::new(words, does), on, false, None);
    });
    *on &= !put_back;
}

fn wall(ui: &Ui, w: &mut Ways) {
    let tip = Tip::new("Wall", "How far across its foot a wall leans: the least is upright");
    land::number(ui, "ground-wall", tip, Ways::default().wall, &mut w.wall, |n| n.ends([0.05, 16.0]).unit("units"));
}

fn weather(ui: &Ui, w: &mut Ways, [rain, settle]: [&str; 2]) {
    let usual = Ways::default();
    let tip = Tip::new("Rain", "How hard water cuts into the ground");
    land::number(ui, rain, tip, usual.rain, &mut w.rain, |n| n.ends([0.0, 1.0]));
    let tip = Tip::new("Settle", "How readily loose ground slides down");
    land::number(ui, settle, tip, usual.settle, &mut w.settle, |n| n.ends([0.0, 1.0]));
}

/// What new land is like, for the whole ground and for a part of it.
fn land_ways(ui: &Ui, w: &mut Ways, [kind, seeds, rise]: [&str; 3]) {
    let words = Style::ALL.map(style);
    let on = Style::ALL.iter().position(|s| *s == w.style).unwrap_or(0);
    if let Some(n) = land::choice(ui, kind, Tip::new("Style", "The country the new land is like"), &words, on) {
        w.style = Style::ALL[n];
    }
    let mut seed = w.seed as f32;
    let tip = Tip::new("Seed", "The same number makes the same ground again");
    if land::number(ui, seeds, tip, 1.0, &mut seed, |n| n.step(0.05, 0)) {
        w.seed = seed.round().clamp(0.0, 1_000_000.0) as u32;
    }
    let tip = Tip::new("Height", "How high the land rises from its lowest place. The style has its own");
    let own = w.style.size().0;
    let mut high = w.rise.unwrap_or(own);
    if land::number(ui, rise, tip, own, &mut high, |n| n.ends([0.5, 64.0]).step(0.05, 1).unit("units")) {
        w.rise = (high != own).then_some(high);
    }
}

/// Does the last step again from the next seed.
fn again(cx: &mut Cx<'_, '_>) {
    if !cx.app.terrain.seeded() {
        return;
    }
    let mut asked = Ok(());
    land::acts(cx.ui, |_| {
        let does = "What you just made, from the next seed and in its place. It stays one step of Undo";
        if Button::new("ground-again", "Another one", does).tone(Tone::Plain).key(Bound::Own(".")).show(cx.ui) {
            asked = cx.app.desk_mut().terrain_again();
        }
    });
    if let Err(why) = asked {
        cx.app.info(why);
    }
}

/// New ground and weather over all of it, and how far that is.
fn whole(cx: &mut Cx<'_, '_>, wear_options: bool) {
    let ui = cx.ui;
    let mut w = cx.app.terrain.ways;
    land_ways(ui, &mut w, ["ground-style", "ground-seed", "ground-rise"]);
    weather(ui, &mut w, ["ground-rain", "ground-settle"]);
    if wear_options {
        let tip = Tip::new("How long", "How many steps Wear it down goes on for. You see each, and can stop at any");
        land::number(ui, "ground-long", tip, Ways::default().long, &mut w.long, |n| n.step(0.5, 0).ends([1.0, 400.0]).unit("steps"));
    }
    cx.app.terrain.ways = w;

    if let Some((name, done, of)) = cx.app.terrain.running() {
        land::say(ui, Level::Info, &format!("{name}, step {done} of {of}"));
        land::progress(ui, Some(done as f32 / of.max(1) as f32));
        land::action_row(ui, |room, buttons| {
            let half = land::half(room);
            if buttons.show(Button::new("ground-stop-run", "Stop here", "Keeps what is done so far, as one step of Undo").width(half)) {
                cx.app.desk_mut().terrain_stop();
            }
            let back = Button::new("ground-drop-run", "Put it back", "Stops, and leaves the ground as it was before").tone(Tone::Plain);
            if buttons.show(back.width(half)) {
                cx.app.desk_mut().terrain_cancel();
            }
        });
        return;
    }
    let mut asked = Ok(());
    land::action_row(ui, |room, buttons| {
        let half = land::half(room);
        if buttons.show(Button::new("ground-wear", "Wear it down", "Lets rain and falling earth shape the whole ground").width(half)) {
            asked = cx.app.desk_mut().terrain_wear();
        }
        let new = Button::new("ground-new", "New ground", "Makes the whole ground again from the style and the seed").tone(Tone::Plain);
        if buttons.show(new.width(half)) {
            asked = cx.app.desk_mut().terrain_renew();
        }
    });
    if let Err(why) = asked {
        cx.app.info(why);
    }
}

fn sheet_checks(tally: &Tally) -> Vec<(Level, String)> {
    let mut rows = Vec::new();
    if tally.whole {
        if tally.holes > 0 {
            let cells = crate::ui::kit::words::thousands(tally.holes as usize);
            let words = if tally.holes == 1 { "ground cell has" } else { "ground cells have" };
            rows.push((Level::Warning, format!("{cells} {words} no floor")));
        }
        match &tally.roam {
            None => rows.push((Level::Info, "Checking who gets where…".into())),
            Some(roam) => {
                rows.extend(falls(roam, tally.holes));
                // Who is held up is said one by one; the rest in one row.
                let held = || roam.slopes.iter().filter(|(_, places)| *places != Some(0));
                rows.extend(held().map(|(name, places)| land::climbs(name, *places)));
                match held().count() {
                    _ if roam.slopes.is_empty() => {}
                    0 => rows.push((Level::Done, "Everyone gets everywhere".into())),
                    n if n < roam.slopes.len() => rows.push((Level::Done, "The others get everywhere".into())),
                    _ => {}
                }
            }
        }
    } else {
        rows.push((Level::Info, "Checking the ground…".into()));
    }
    let level = if tally.blocks * 10 >= MAX_BLOCKS * 9 { Level::Warning } else { Level::Done };
    rows.push((level, format!("{} of {MAX_BLOCKS} ground blocks used", tally.blocks)));
    rows
}

/// Whether a player who starts on the ground gets off the edge of it.
fn falls(roam: &Roam, holes: u64) -> Option<(Level, String)> {
    Some(match roam.off {
        Some(None) if holes > 0 => return None,
        Some(None) => (Level::Done, "Nobody can fall off the map".into()),
        Some(Some([x, y])) => (Level::Warning, format!("A player can walk off the ground's edge at {x:.0}, {y:.0}")),
        None if roam.starts == 0 => (Level::Info, "Add a player start to check who can fall off the map".into()),
        None => (Level::Info, "No player start is on the ground, so who can fall off is not known".into()),
    })
}

fn checks(ui: &Ui, app: &App) {
    for (level, words) in sheet_checks(&app.terrain.tally()).into_iter().chain(cave_checks(&app.terrain)) {
        land::say(ui, level, &words);
    }
}

/// Structure faces are counted by the chosen BSP's tag. The ground sheet
/// checks count their own blocks across the level.
pub(super) fn structure_facts(app: &mut App) -> Option<String> {
    let index = usize::from(app.bsp_now()?);
    let tag = *app.session.scenario()?.structure_bsps().ok()?.get(index)?;
    bsp_faces(&app.bsp_groups(), tag)
}

fn bsp_faces(groups: &[geometry_edit::areas::BspGroup], tag: map::TagId) -> Option<String> {
    let group = groups.iter().find(|group| group.tag == tag)?;
    let faces = group.faces();
    let unit = if faces == 1 { "face" } else { "faces" };
    Some(format!("{} · {} {unit}", group.label, crate::ui::kit::words::thousands(faces)))
}

fn empty(cx: &mut Cx<'_, '_>) {
    let plate = !cx.app.terrain_plates().is_empty();
    let lay = if plate { "Replace floor plate" } else { "Lay ground sheet" };
    let detail = structure_facts(cx.app).unwrap_or_else(|| {
        if plate { "The floor plate can be replaced with sculptable ground" }
        else { "Lay a sheet to sculpt ground, or edit the level's structure" }.to_owned()
    });
    let picked = feedback::empty_state_actions(
        cx.ui, "", "No ground sheet", &detail, &["Edit geometry", lay], Some(7.0 * size::ROW),
    );
    let result = match picked {
        Some(0) => cx.app.take_world_tool(WorldTool::Geometry),
        Some(1) => cx.app.terrain_lay_first(true),
        _ => return,
    };
    if let Err(why) = result {
        cx.app.error(why);
    }
}

/// Who goes in each cave, where a roof is gone, and that the game has none of
/// their rock till the ground is built.
fn cave_checks(tool: &TerrainTool) -> Vec<(Level, String)> {
    let mut out = Vec::new();
    let list = |who: &[String]| match who {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    };
    for dug in tool.caves() {
        let title = caves::title(&dug.cave.id);
        let who = tool.goes_in(dug);
        let named = |ok: Option<bool>| who.iter().filter(|w| w.ok == ok).map(|w| format!("the {}", w.name.replace('_', " "))).collect::<Vec<_>>();
        let (fit, not, unknown) = (named(Some(true)), named(Some(false)), named(None));
        let mut words = Vec::new();
        if !fit.is_empty() {
            words.push(format!("{title} lets in {}", list(&fit)));
        }
        if !not.is_empty() {
            words.push(if fit.is_empty() { format!("{title} does not let in {}", list(&not)) } else { format!("Not {}", list(&not)) });
        }
        if !unknown.is_empty() {
            words.push(format!("Whether {} would fit in {title} is not known", list(&unknown)));
        }
        if !words.is_empty() {
            // One that is too narrow for the first of them, the player, is no
            // way in for anyone.
            let level = if who.first().is_some_and(|w| w.ok == Some(false)) { Level::Warning } else { Level::Done };
            out.push((level, words.join(". ")));
        }
    }
    let Some(ground) = tool.sheet().map(|s| s.ground()) else { return out };
    for (id, at) in ground.thin_roofs() {
        let words = format!("The roof of {} comes out of the ground at {:.0}, {:.0}: raise the ground there, or take its arrow down", caves::title(id), at[0], at[1]);
        out.push((Level::Warning, words));
    }
    let built = tool.built_caves();
    if ground.caves().iter().any(|c| !built.contains(&c.cave)) {
        out.push((Level::Info, "A running game shows a new cave once the ground is built in".to_owned()));
    }
    out
}

/// What the built map has of the ground, what puts the rest in, and the
/// floor plate it can take the place of.
fn built(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut asked = Ok(());
    if !cx.app.terrain_plates().is_empty() {
        land::say(ui, Level::Info, "The level still has its floor plate as well");
        land::acts(ui, |_| {
            let does = "Leaves the ground in its place. What stands on the plate stands on the ground";
            if Button::new("ground-plate", "Take the floor plate away", does).show(ui) {
                asked = cx.app.terrain_take_plates().map(drop);
            }
        });
    }
    if cx.app.new_map_running().is_some() {
        land::say(ui, Level::Info, "A map is being built");
        land::progress(ui, None);
        crate::perf::keep_drawing("ground-build");
        #[cfg(not(feature = "native"))]
        building(cx);
    } else if cx.app.terrain.as_built() && cx.app.deep_level().is_empty() {
        land::say(ui, Level::Done, "The built map has the ground as it is");
    } else if cx.app.opened_package().is_none() {
        land::say(ui, Level::Info, "Only a map you made can have its ground built in");
        #[cfg(not(feature = "native"))]
        download(cx);
    } else {
        let (level, words) = if !cx.app.deep_level().is_empty() {
            (Level::Warning, "The game cannot walk this map as it was built: build the ground in again before you play it")
        } else if cx.app.terrain.in_map() {
            (Level::Info, "The ground has changed since the map was built")
        } else {
            (Level::Info, "The built map does not have this ground yet")
        };
        land::say(ui, level, words);
        let unsaved = cx.app.session.is_dirty().then_some("Save the level first: the ground is built into the saved map");
        land::acts(ui, |_| {
            let build = Button::new("ground-build", "Build it in", "Builds the ground into the map, so it is there without Studio");
            if build.off(unsaved).show(ui) {
                asked = cx.app.terrain_build().map_err(|e| e.to_string());
            }
        });
    }
    if let Err(why) = asked {
        cx.app.info(why);
    }
}

/// The step of the build that runs in a worker of the page's, and its Stop.
#[cfg(not(feature = "native"))]
pub(super) fn building(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(step) = cx.app.new_map_running().map(|r| r.step()) else { return };
    land::say(ui, Level::Info, &step);
    land::acts(ui, |_| {
        if Button::new("ground-stop", "Stop", "Ends the build. The map stays as it was").show(ui) {
            cx.app.stop_new_map();
        }
    });
}

/// The ground of a level of the disc, for a map somebody makes of it.
#[cfg(not(feature = "native"))]
fn download(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    land::acts(ui, |_| {
        let does = "Saves the ground as a file, for h2studio to build into a map";
        if !Button::new("ground-download", "Download the ground", does).show(ui) {
            return;
        }
        match cx.app.terrain.sheet().map(|s| s.recipe().text()) {
            Some(Ok(text)) => cx.app.start.ask(Ask::Download { name: ground_edit::recipe::FILE.to_owned(), bytes: text.into_bytes() }),
            Some(Err(why)) => cx.app.error(why),
            None => {}
        }
    });
}

impl Ground {
    fn water(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(sheet) = cx.app.terrain.sheet() else { return };
        let (now, start) = (sheet.ground().water(), sheet.recipe().z);
        let tip = Tip::new("Fills below", "The height still water lies at. It fills every place lower than that");
        let asked = self.water.show(ui, &now, |level| {
            land::optional(ui, "ground-water", tip, "No water", start, level, |n| n.step(0.05, 1).unit("units"))
        });
        if let Some(level) = asked
            && let Err(why) = cx.app.desk_mut().terrain_do("Water", vec![Op::Water { level }])
        {
            cx.app.info(why);
        }
        if cx.app.terrain.sheet().and_then(|sheet| sheet.ground().water()).is_some() {
            super::water::level_look(cx);
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.terrain.sheet().is_none() && cx.app.terrain.problem().is_none() && cx.app.terrain.opening().is_none() {
            return empty(cx);
        }
        if !land::ready(cx) {
            return;
        }
        let tools = TOOLS.map(|tool| Tile {
            id: tool.id(),
            icon: icon(tool),
            tip: Tip::new(tool.name(), does(tool)),
            on: cx.app.terrain.tool == tool,
            off: None,
        });
        if let Some(n) = tile::grid(ui, 4, &tools) {
            cx.app.terrain.tool = TOOLS[n];
        }
        let tool = cx.app.terrain.tool;
        form::band_with(ui, "ground-tool", tool.name(), "", &mut self.open[0], size::TOOL + space::ICON, || {
            let more = Tool::new("ground-more", Icon::Down, "More ground tools", "Choose another way to shape the ground")
                .on(MORE_TOOLS.contains(&tool)).show(ui);
            button::fly_out(ui, "ground-more", more, || {
                for other in MORE_TOOLS {
                    if MenuRow::new(other.id(), other.name()).icon(icon(other)).does(does(other)).radio(tool == other).show(ui) {
                        cx.app.terrain.tool = other;
                    }
                }
            });
        });
        if self.open[0] {
            let tool = cx.app.terrain.tool;
            let here = cx.app.terrain.sheet().map_or(0.0, |s| s.recipe().z);
            options(ui, tool, &mut cx.app.terrain.ways, here);
            again(cx);
        }
        let mut wear_pressed = false;
        form::band_with(ui, "ground-whole", "Whole ground", "", &mut self.open[1], size::TOOL, || {
            wear_pressed = Tool::new("ground-wear-options", Icon::More, "Wear settings", "Shows how long to wear down the ground")
                .switch(self.wear_options).show(ui);
        });
        if wear_pressed {
            self.wear_options = !self.open[1] || !self.wear_options;
            self.open[1] = true;
        }
        if self.open[1] {
            whole(cx, self.wear_options);
        }
        form::band(ui, "ground-water-band", "Water level", "", &mut self.open[2]);
        if self.open[2] {
            self.water(cx);
        }
        form::band_with(ui, "ground-checks", "Checks", "", &mut self.open[3], size::TOOL, || {
            if Tool::new("#ground-built", Icon::More, "In the built map", "Shows the build status and actions").switch(self.built_open).show(ui) {
                self.built_open = !self.built_open;
            }
        });
        if self.open[3] {
            checks(ui, cx.app);
        }
        if self.built_open {
            built(cx);
        }
    }
}

impl Hand for Ground {
    fn tool(&self) -> WorldTool {
        WorldTool::Ground
    }

    fn icon(&self) -> Icon {
        Icon::Ground
    }

    fn name(&self) -> &'static str {
        "Ground"
    }

    fn does(&self) -> &'static str {
        "Shapes the land: hills, cliffs, ramps and water"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.app.terrain.sheet().is_none() {
            return;
        }
        let tool = cx.app.terrain.tool;
        if matches!(tool, ShapeTool::Slice | ShapeTool::Mirror | ShapeTool::Water | ShapeTool::Cave | ShapeTool::Edge) {
            return;
        }
        let strength = (tool.brushes() || tool == ShapeTool::Erode).then_some("Strength");
        land::bristles(cx, size::GROUND_BRUSH, strength, !matches!(tool, ShapeTool::PullUp | ShapeTool::Lock | ShapeTool::CutOut | ShapeTool::Hole));
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(PANE, "Ground", Icon::Ground, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        land::inspector(ui, "##ground-pane", room, || self.draw(cx));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let under = app.terrain.under()?;
        Some((app.terrain.tool.name().to_owned(), format!("{:.1} high  Slope {:.0}\u{b0}", under.z, under.slope)))
    }

    fn status(&self, app: &App) -> Status {
        let hint = land::not_ready(app).unwrap_or_else(|| {
            let more = match app.terrain.grips().is_empty() {
                true => "",
                false if app.terrain.caving() => " The handles change the cave you dug or pressed last.",
                false => " Its handles change what you just did.",
            };
            format!("{}{more}", hint(&app.terrain))
        });
        Status { hint, cells: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_and_more_menu_offer_every_shape_tool_once() {
        for tool in ShapeTool::ALL {
            assert_eq!(TOOLS.iter().chain(&MORE_TOOLS).filter(|&&one| one == tool).count(), 1, "{tool:?}");
        }
        assert_eq!(&TOOLS[..4], &[ShapeTool::Raise, ShapeTool::Dig, ShapeTool::Smooth, ShapeTool::Flatten]);
    }

    #[test]
    fn incomplete_counts_do_not_pass_ground_checks() {
        let mut tally = Tally { blocks: 25, ..Tally::default() };
        let pending = sheet_checks(&tally);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].0, Level::Info);
        assert!(pending[1].1.starts_with("25 of "));
        tally.whole = true;
        assert_eq!(sheet_checks(&tally)[0].0, Level::Info, "where people get to is still worked out");
        let slopes = vec![("player".into(), Some(0)), ("warthog".into(), Some(2)), ("scorpion".into(), Some(0))];
        tally.roam = Some(Roam { starts: 1, off: Some(None), slopes });
        let complete = sheet_checks(&tally);
        assert_eq!(complete[0], (Level::Done, "Nobody can fall off the map".into()));
        assert_eq!(complete[1], (Level::Warning, "A Warthog can't climb 2 slopes".into()));
        assert_eq!(complete[2], (Level::Done, "The others get everywhere".into()));
        assert_eq!(complete.len(), 4, "with the blocks used");
        tally.holes = 12;
        assert_eq!(sheet_checks(&tally)[0], (Level::Warning, "12 ground cells have no floor".into()));
        assert!(!sheet_checks(&tally).iter().any(|(_, words)| words.contains("Nobody")), "a hole is a way to fall");
    }

    #[test]
    fn a_way_off_the_ground_says_where_and_a_missing_start_is_no_pass() {
        let mut roam = Roam { starts: 1, off: Some(Some([4.0, 60.0])), slopes: Vec::new() };
        assert_eq!(falls(&roam, 0), Some((Level::Warning, "A player can walk off the ground's edge at 4, 60".into())));
        roam.off = None;
        assert_eq!(falls(&roam, 0).unwrap().0, Level::Info);
        roam.starts = 0;
        assert!(falls(&roam, 0).unwrap().1.starts_with("Add a player start"));
    }

    #[test]
    fn faces_come_from_the_chosen_structure_only() {
        let group = |id, faces| geometry_edit::areas::BspGroup {
            tag: map::TagId(id),
            name: format!("rooms\\{id}"),
            label: format!("BSP {id}"),
            clusters: vec![geometry_edit::areas::AreaRow {
                target: geometry_edit::Target::new(geometry_edit::TargetKind::Cluster, map::TagId(id), 0),
                name: "Cluster 0".into(),
                label: String::new(),
                faces,
                local: true,
            }],
            instances: Vec::new(),
        };
        let groups = [group(1, 200), group(2, 1)];
        assert_eq!(bsp_faces(&groups, map::TagId(2)).as_deref(), Some("BSP 2 · 1 face"));
        assert_eq!(bsp_faces(&groups, map::TagId(3)), None);
    }

    #[test]
    fn every_tool_says_what_a_press_does_and_no_two_look_alike() {
        let mut tool = TerrainTool::default();
        let mut hints = Vec::new();
        for (n, one) in ShapeTool::ALL.into_iter().enumerate() {
            tool.tool = one;
            hints.push(hint(&tool));
            assert!(ShapeTool::ALL[..n].iter().all(|was| icon(*was) != icon(one)), "{one:?} has another's icon");
            assert!(!does(one).ends_with('.'), "a tooltip is one sentence with no stop");
        }
        hints.sort();
        hints.dedup();
        assert_eq!(hints.len(), ShapeTool::ALL.len());
    }

    #[test]
    fn a_new_cave_says_it_waits_for_the_build() {
        use ground_edit::{Recipe, Step};
        let field = Recipe { at: [0, 0], blocks: [1, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() };
        let mut tool = TerrainTool::default();
        assert!(cave_checks(&tool).is_empty());
        let cave = CaveWays::default().plan(1).cave("den", &field.make().unwrap(), &[[16.0, 8.0], [16.0, 40.0]]).unwrap();
        tool.lay_for_test(Recipe { steps: vec![Step::new("Cave", vec![Op::Cave(cave)])], ..field });
        let said = cave_checks(&tool);
        assert!(matches!(&said[..], [(Level::Info, words)] if words.contains("built in")), "{}", said.len());
        tool.build_for_test();
        assert!(cave_checks(&tool).is_empty());
    }

    #[test]
    fn the_copy_and_flatten_hints_follow_what_was_set() {
        let mut tool = TerrainTool::default();
        tool.tool = ShapeTool::Copy;
        assert!(hint(&tool).starts_with("Press on the ground to copy"));
        tool.source = Some([1.0, 2.0]);
        assert!(hint(&tool).starts_with("Drag to where the copy goes"));
        tool.tool = ShapeTool::Flatten;
        let before = hint(&tool);
        tool.ways.level = Some(3.0);
        assert_ne!(hint(&tool), before);
    }
}
