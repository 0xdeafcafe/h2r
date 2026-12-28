//! What a press can pick that is not placed in the level: a surface that
//! stops players, a part of the ground bots or the AI walk on, a thing the
//! running game made, the sky, and a tag. Each says what it is and has the
//! way to where it is changed.

use map::TagId;
use scenario_edit::collision_view::{CollisionSurface, SurfaceClass};
use scenario_edit::geometry::Vec3;
use scenario_edit::nav_view::{BotLinkKind, NavPick, SpotKind, SpotState};

use super::placed::live_rows;
use super::shown;
use crate::app::environment::SkyPick;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::play::live_object;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, TagField};
use crate::ui::kit::form;
use crate::ui::kit::layout::{self, Len};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::screens::parts::leaf;
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;
use crate::ui::tags::class;

/// Less than this many square units is no area: its corners are on a line.
const NO_AREA: f32 = 1.0e-6;
/// Corners this far off the plane they belong to are worth saying.
const OFF_PLANE: f32 = 0.05;

/// The bands: what it is, and what goes with it.
pub(super) struct Seen {
    open: [bool; 2],
}

impl Default for Seen {
    fn default() -> Self {
        Self { open: [true, false] }
    }
}

fn place(p: Vec3) -> String {
    format!("{:.2}, {:.2}, {:.2}", p[0], p[1], p[2])
}

fn yes(on: bool) -> String {
    if on { "Yes" } else { "No" }.to_owned()
}

/// A row of a pick: its id, its name, what it means and its value.
type Fact = (&'static str, &'static str, &'static str, String);

/// What is wrong with a surface, if something is, or worth a look.
fn wrong(s: &CollisionSurface) -> Option<(Level, String)> {
    if !s.plane.iter().chain(s.ring.iter().flatten()).all(|x| x.is_finite()) {
        return Some((Level::Error, "Its corners are not numbers, so players and shots go through here. Building the level's collision again replaces it".into()));
    }
    if s.ring.len() < 3 {
        return Some((Level::Error, format!("It has {} corners and needs three to stop anything: this is a gap", s.ring.len())));
    }
    if s.area() < NO_AREA {
        return Some((Level::Warning, "Its corners are on one line, so it stops nothing. The game's own levels have a few".into()));
    }
    let n = s.normal();
    let off = s.ring.iter().map(|p| (n[0] * p[0] + n[1] * p[1] + n[2] * p[2] - s.plane[3]).abs()).fold(0.0, f32::max);
    if off > OFF_PLANE {
        return Some((Level::Warning, format!("Its corners are up to {off:.2} units off the flat the game uses, so a player can stand over what is drawn or sink in")));
    }
    matches!(s.class, SurfaceClass::CollisionOnly).then(|| (Level::Info, "Nothing is drawn over it: a wall no one sees, or a hole in what is drawn".into()))
}

fn link_words(kind: BotLinkKind) -> &'static str {
    match kind {
        BotLinkKind::Walk => "Walk",
        BotLinkKind::Drop => "Drop down",
        BotLinkKind::Jump => "Jump",
        BotLinkKind::CrouchJump => "Crouch jump",
        BotLinkKind::Teleporter => "Teleporter",
        BotLinkKind::Lift => "Lift",
        BotLinkKind::Elevator => "Elevator",
    }
}

fn spot_words(kind: SpotKind) -> &'static str {
    match kind {
        SpotKind::Bounce => "Superbounce",
        SpotKind::Strip => "Superbounce along an edge",
        SpotKind::Crouch => "Crouch jump",
    }
}

fn state_words(state: SpotState) -> &'static str {
    match state {
        SpotState::Proven => "Proven in the game",
        SpotState::Failed => "Failed in the game",
        SpotState::Dead => "Training found nothing",
        SpotState::Learned => "Learned",
        SpotState::Training => "In training",
        SpotState::Likely => "Likely, not tried",
    }
}

/// What a pick of the ground is: its name, its number, what it means, its
/// rows and what it leads to.
struct Walk {
    name: &'static str,
    note: String,
    means: &'static str,
    wrong: Option<&'static str>,
    facts: Vec<Fact>,
    leads: Vec<String>,
}

fn walk(app: &App, pick: NavPick) -> Option<Walk> {
    let session = &app.session;
    let of = |name, note, means| Walk { name, note, means, wrong: None, facts: Vec::new(), leads: Vec::new() };
    match pick {
        NavPick::Sector(i) => {
            let all = session.pathfinding()?;
            let s = all.sectors.get(i)?;
            let mut out = of("AI ground", format!("sector {}", s.sector), "Ground the campaign's characters can cross, as the level came with it");
            out.facts.push(("walk-floor", "A floor", "No is a wall or a ceiling", yes(s.floor())));
            if s.hint != 0xffff {
                out.facts.push(("walk-hint", "Hint", "The number of the hint that is on it: where to jump, climb or hide", s.hint.to_string()));
            }
            for l in &s.links {
                let link = all.links.iter().find(|k| k.bsp == s.bsp && k.link == *l);
                let other = link.and_then(|k| if k.left == Some(s.sector) { k.right } else { k.left });
                out.leads.push(other.map_or_else(|| "An open edge".to_owned(), |o| format!("Sector {o}")));
            }
            Some(out)
        }
        NavPick::BotPoly(i) => {
            let all = session.bot_nav()?;
            let p = all.polys.get(i)?;
            let mut out = of("Bot ground", format!("piece {}", p.poly), "Ground a bot can walk on");
            out.wrong = p.out_of_map.then_some("It is outside where a match is played, so no bot plans a way over it");
            out.facts.push(("walk-middle", "Middle", "In world units", place(p.center())));
            for l in all.links.iter().filter(|l| l.from == i || l.to == i) {
                let (way, other) = if l.from == i { ("to", l.to) } else { ("from", l.from) };
                out.leads.push(format!("{} {way} piece {}", link_words(l.kind), all.polys.get(other)?.poly));
            }
            Some(out)
        }
        NavPick::BotLink(i) => {
            let all = session.bot_nav()?;
            let l = all.links.get(i)?;
            let mut out = of("Bot way", link_words(l.kind).to_lowercase(), "How a bot gets from one piece of ground to the next");
            out.facts.extend([
                ("walk-from", "From", "The piece of ground it leaves", format!("Piece {}", all.polys.get(l.from)?.poly)),
                ("walk-to", "To", "The piece of ground it comes to", format!("Piece {}", all.polys.get(l.to)?.poly)),
                ("walk-one-way", "One way only", "A bot cannot come back by it", yes(l.one_way)),
                ("walk-leaves", "Leaves at", "In world units", place(l.a)),
                ("walk-lands", "Lands at", "In world units", place(l.b)),
            ]);
            Some(out)
        }
        NavPick::Spot(i) => {
            let s = session.bot_nav()?.spots.get(i)?;
            let mut out = of("Jump spot", state_words(s.state()).to_lowercase(), "A place where a player can jump higher than they should");
            out.facts.extend([
                ("walk-kind", "What it is", "How the jump is done", spot_words(s.kind()).to_owned()),
                ("walk-state", "Known", "What has been tried of it", state_words(s.state()).to_owned()),
                ("walk-stand", "Stand at", "In world units", place(s.stand)),
                ("walk-score", "Score", "How likely the shape of the ground makes it", format!("{:.2}", s.score)),
            ]);
            if s.tries > 0 {
                out.facts.push(("walk-tries", "In training", "The tries that bounced", format!("{} of {}", s.hits, s.tries)));
            }
            if s.trials > 0 {
                out.facts.push(("walk-trials", "In the game", "The runs in the game that bounced", format!("{} of {}", s.ok, s.trials)));
            }
            out.facts.push(("walk-ghost", "A run is kept", "The way it was done, to be played back", yes(s.ghost)));
            Some(out)
        }
    }
}

/// `Go to it`, and beside it another button's id, words and what it does.
/// Whether the other was pressed.
fn acts(cx: &mut Cx<'_, '_>, other: Option<(&str, &str, &str)>) -> bool {
    let ui = cx.ui;
    let mut pressed = false;
    land::acts(ui, |w| {
        let buttons = [Len::REST; 2];
        let count = if other.is_some() { 2 } else { 1 };
        layout::across(ui, [w, size::button()], &buttons[..count], space::word(), |n, cell| {
            if n == 0 {
                let frame = Button::new("seen-go", "Go to it", "Brings it to the middle of the picture").key(Bound::Shell(Command::Frame));
                if frame.width(cell.width()).show(ui) {
                    cx.actions.push(Action::FocusSelected);
                }
            } else if let Some((id, words, does)) = other {
                pressed = Button::new(id, words, does).tone(Tone::Primary).width(cell.width()).show(ui);
            }
        });
    });
    pressed
}

fn take(cx: &mut Cx<'_, '_>, tool: WorldTool) {
    if let Err(why) = cx.app.take_world_tool(tool) {
        cx.app.info(why);
    }
}

impl Seen {
    /// A surface that stops players and shots.
    pub(super) fn surface(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(s) = cx.app.session.selected_surface_data().cloned() else { return };
        form::band(ui, "surface", "Collision", &format!("surface {}", s.surface), &mut self.open[0]);
        if self.open[0] {
            if let Some((level, words)) = wrong(&s) {
                land::say(ui, level, &words);
            }
            let from = s.instance.map_or_else(|| "The structure".to_owned(), |i| format!("Built-in piece {i}"));
            shown(ui, "surface-of", Tip::new("Part of", "What it was built from"), &from);
            shown(ui, "surface-area", Tip::new("Area", "In square world units"), &format!("{:.2}", s.area()));
            shown(ui, "surface-covered", Tip::new("Drawn over", "How much of it has something drawn on it"), &format!("{:.0}%", s.covered * 100.0));
            let breaks = if s.breakable == 0xff { "No".to_owned() } else { format!("Yes, number {}", s.breakable) };
            shown(ui, "surface-breaks", Tip::new("Breaks", "Glass and the like, which a shot takes away"), &breaks);
            let tip = Tip::new("Material", "Its number in the level's list of what things sound and mark like");
            shown(ui, "surface-material", tip, &s.material.to_string());
            if acts(cx, Some(("surface-edit", "Edit its shape", "Takes the Geometry tool, which changes what is drawn and what stops together"))) {
                take(cx, WorldTool::Geometry);
            }
        }
        form::band(ui, "surface-corners", "Corners", &s.ring.len().to_string(), &mut self.open[1]);
        for (i, p) in s.ring.iter().enumerate().filter(|_| self.open[1]) {
            let (id, name) = (format!("surface-corner-{i}"), format!("Corner {}", i + 1));
            shown(ui, &id, Tip::new(&name, "In world units"), &place(*p));
        }
    }

    /// Ground the AI or the bots walk on, a way between two of its pieces,
    /// or a spot to jump from.
    pub(super) fn ground(&mut self, cx: &mut Cx<'_, '_>, pick: NavPick) {
        let ui = cx.ui;
        let Some(w) = walk(cx.app, pick) else { return };
        form::band(ui, "walk", w.name, &w.note, &mut self.open[0]);
        if self.open[0] {
            land::say(ui, Level::Info, w.means);
            if let Some(why) = w.wrong {
                land::say(ui, Level::Warning, why);
            }
            for (id, name, does, value) in &w.facts {
                shown(ui, id, Tip::new(name, does), value);
            }
            acts(cx, None);
        }
        if w.leads.is_empty() {
            return;
        }
        form::band(ui, "walk-leads", "Leads to", &w.leads.len().to_string(), &mut self.open[1]);
        for (i, words) in w.leads.iter().enumerate().filter(|_| self.open[1]) {
            let (id, name) = (format!("walk-lead-{i}"), format!("{}", i + 1));
            shown(ui, &id, Tip::new(&name, "What is on the other side"), words);
        }
    }

    /// A thing the running game made that the level does not place: a
    /// dropped weapon, a player, a shot.
    pub(super) fn loose(&mut self, cx: &mut Cx<'_, '_>, tag: Option<TagId>) {
        let ui = cx.ui;
        let Some(object) = live_object::selected(cx.app) else {
            return land::say(ui, Level::Info, "The game no longer has it");
        };
        let name = object.tag.as_deref().map_or("Something in the game", leaf);
        form::band(ui, "loose", name, if object.stale { "stopped" } else { "running" }, &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        land::say(ui, Level::Info, "The game made it while it ran, so it is not saved with the level");
        live_rows(ui, &object);
        let open = tag.map(|_| ("loose-tag", "Open its tag", "What it is made of, in a tab of its own"));
        if acts(cx, open)
            && let Some(tag) = tag
        {
            self.open_tag(cx, tag);
        }
    }

    /// A tag that was picked with nothing that is made of it.
    pub(super) fn tag(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let ui = cx.ui;
        cx.app.sync_tags();
        let Some((path, group)) = cx.app.tags.tag(tag).map(|t| (t.name.clone(), t.group)) else {
            return land::say(ui, Level::Warning, "This level does not hold that tag");
        };
        let class = group.to_string();
        form::band(ui, "tag", leaf(&path), &class, &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        let tip = Tip::new("Tag", "What was picked. It is changed in its own tab").note(&path);
        let mut open = false;
        land::property(ui, "tag-path", tip, None, |width| {
            let off = Some("It is changed in its own tab");
            let field =
                TagField { id: "tag-path", tip, icon: class::icon(group), path: &path, class: &class, missing: false, takes: &[], width, change: Change::None, off };
            open = field.show(ui).is_some();
        });
        land::acts(ui, |w| {
            open |= Button::new("tag-open", "Open it", "Opens it in a tab").tone(Tone::Primary).width(w).show(ui);
        });
        if open {
            self.open_tag(cx, tag);
        }
    }

    fn open_tag(&self, cx: &mut Cx<'_, '_>, tag: TagId) {
        cx.actions.push(Action::OpenDoc(crate::app::Doc::Tag(tag)));
    }

    /// The sky, its clouds or its sun.
    pub(super) fn sky(&mut self, cx: &mut Cx<'_, '_>, pick: SkyPick) {
        let ui = cx.ui;
        let (name, words) = match pick {
            SkyPick::Sky => ("The sky", "Its colours, its light and the time of day are the Sky tool's"),
            SkyPick::Clouds => ("The clouds", "How many there are, how they look and where they drift are the Sky tool's"),
            SkyPick::Sun => ("The sun", "Where it stands and how it shines are the Sky tool's"),
        };
        form::band(ui, "sky", name, "", &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        land::say(ui, Level::Info, words);
        let mut go = false;
        land::acts(ui, |w| {
            go = Button::new("sky-take", "Take the Sky tool", "Its pane has all of the sky").tone(Tone::Primary).width(w).show(ui);
        });
        if go {
            take(cx, WorldTool::Sky);
        }
    }

    /// Part of the level's own shape is open to be changed: that is the
    /// Geometry tool's.
    pub(super) fn shape(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "shape", "The level's shape", "open", &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        parts::lines(ui, crate::ui::kit::icon::Icon::Mesh, crate::theme::TEXT, "What is picked are corners and faces. The Geometry pane has what can be done with them");
        let mut go = false;
        let off = (cx.app.world_tool() == WorldTool::Geometry).then_some("The Geometry tool is in hand: its pane is beside this one");
        land::acts(ui, |w| {
            let does = "Its pane has all that can be done with them";
            go = Button::new("shape-take", "Take Geometry", does).tone(Tone::Primary).width(w).off(off).show(ui);
        });
        if go {
            take(cx, WorldTool::Geometry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(ring: Vec<Vec3>) -> CollisionSurface {
        CollisionSurface {
            bsp: 0,
            surface: 3,
            instance: None,
            plane: [0.0, 0.0, 1.0, 0.0],
            flags: 0,
            breakable: 0xff,
            material: 0,
            ring,
            class: SurfaceClass::Drawn,
            covered: 1.0,
        }
    }

    #[test]
    fn a_surface_says_the_worst_that_is_wrong_with_it() {
        let square = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(wrong(&surface(square.clone())).is_none());
        assert_eq!(wrong(&surface(vec![[0.0; 3], [1.0, 0.0, 0.0]])).unwrap().0, Level::Error);
        let mut raised = surface(square.clone());
        raised.plane[3] = 0.5;
        assert!(wrong(&raised).unwrap().1.contains("0.50 units off"));
        let mut unseen = surface(square.clone());
        unseen.class = SurfaceClass::CollisionOnly;
        assert_eq!(wrong(&unseen).unwrap().0, Level::Info);
        let mut broken = surface(square);
        broken.ring[0][0] = f32::NAN;
        assert!(wrong(&broken).unwrap().1.contains("not numbers"));
    }

    #[test]
    fn with_no_level_no_ground_is_picked() {
        assert!(walk(&App::new(), NavPick::BotPoly(0)).is_none());
        assert!(walk(&App::new(), NavPick::Sector(0)).is_none());
    }
}
