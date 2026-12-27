//! Block-out (docs/apps/studio/blockout.md): a level laid out in plain
//! brushes on a grid. The pane is here while the mode is on: what the next
//! brush is, the picked one, and the plan the brushes may be made from. The
//! browser has no plan, and builds the level with its brushes where h2studio
//! has the game stand the player in it.

#[cfg(feature = "native")]
mod plan;

use blockout_build::Form;
use dear_imgui_rs::Ui;
use forge_shapes::units::GRIDS;

#[cfg(not(feature = "native"))]
use super::ground;
use super::land;
use crate::app::App;
use crate::app::blockout_bench::{self as bench, Settings};
use crate::app::blockout_tools::{Gesture, TOOLS, gesture};
#[cfg(feature = "native")]
use crate::app::{plan_marks, reference as cards};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Combo;
use crate::ui::kit::form;
#[cfg(feature = "native")]
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
#[cfg(feature = "native")]
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;
#[cfg(feature = "native")]
use crate::ui::{Studio, reference};

pub(super) const ID: &str = "blockout";

pub(super) struct Blockout {
    /// The next brush, the picked one, its faces, how it measures up, the
    /// cards for it, and the plan.
    open: [bool; 6],
    #[cfg(feature = "native")]
    plan: plan::Plan,
}

impl Default for Blockout {
    fn default() -> Self {
        Self {
            open: [true, true, false, true, false, true],
            #[cfg(feature = "native")]
            plan: Default::default(),
        }
    }
}

/// Whether the mode is on, or something of it is what is in front.
#[cfg(feature = "native")]
pub(super) fn holds(app: &App) -> bool {
    app.blockout.on || Studio::world_blockout(app).is_some()
}

/// Whether the mode is on.
#[cfg(not(feature = "native"))]
pub(super) fn holds(app: &App) -> bool {
    app.blockout.on
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// What a press on the grid does with the shape `tool`.
fn hint(tool: &str) -> &'static str {
    match gesture(tool) {
        Some(Gesture::Rect) => "Drag from corner to corner on the grid",
        Some(Gesture::Line) => "Drag from one end to the other on the grid",
        _ => "Press on the grid",
    }
}

/// What the picked brush is called under its name.
fn made_as(s: &Settings) -> String {
    if s.kind.is_empty() || s.kind.eq_ignore_ascii_case(&s.id) { String::new() } else { capital(&s.kind) }
}

/// The materials by set. The one picked.
fn material(ui: &Ui, id: &str, tip: Tip<'_>, now: &str) -> Option<String> {
    let mut picked = None;
    land::property(ui, id, tip, None, |w| {
        Combo::new(id, tip, &bench::material_name(now), w).list(ui, || {
            for (set, rows) in bench::material_sets() {
                menu::group(ui, &set);
                for (value, name, role) in rows {
                    if MenuRow::new(&format!("{id}-{value}"), &name).does(&role).radio(value == now).show(ui) {
                        picked = Some(value);
                    }
                }
            }
        });
    });
    picked.filter(|p| p != now)
}

impl Blockout {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##blockout-pane", room, || {
            #[cfg(feature = "native")]
            let front = Studio::world_blockout(cx.app);
            // What was opened by its address is of a level that may not be
            // the one in block-out.
            #[cfg(feature = "native")]
            if let Some((kind, rest)) = &front {
                let map = if kind == bench::KIND { bench::parse(rest).map(|(map, _)| map) } else { Some(rest.as_str()) };
                if map.is_none() || map != cx.app.blockout.map() {
                    land::say(ui, Level::Warning, "That is part of another level's block-out. Open that level first");
                }
            }
            self.next(cx);
            let id = cx.app.blockout.selected.clone();
            if let Some(s) = id.and_then(|id| cx.app.blockout.settings(&id)) {
                self.picked(cx, &s);
            }
            #[cfg(feature = "native")]
            {
                if front.as_ref().is_some_and(|(kind, _)| kind == plan_marks::KIND) {
                    self.open[5] = true;
                }
                form::band(ui, "blockout-plan", "Plan", "", &mut self.open[5]);
                if self.open[5] {
                    self.plan.draw(cx);
                }
            }
        });
    }

    fn next(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let b = &mut cx.app.blockout;
        let words = TOOLS.map(capital);
        let on = TOOLS.iter().position(|t| *t == b.tool).unwrap_or(TOOLS.len());
        form::band(ui, "blockout-next", "The next brush", words.get(on).map_or("", String::as_str), &mut self.open[0]);
        if self.open[0] {
            let names = words.each_ref().map(String::as_str);
            if let Some(n) = land::one_of(ui, "blockout-shape", Tip::new("Shape", "What a press or a drag on the grid makes"), &names, on) {
                b.tool = TOOLS[n].to_owned();
            }
            land::say(ui, Level::Info, hint(&b.tool));
            let does = "It takes away from what it stands in: a doorway, a window, a pit";
            land::tick(ui, "blockout-cut", "It", "Cuts", does, &mut b.new_cut);
            let does = "A face that is dragged stops at another brush's";
            land::tick(ui, "brush-snap-face", "Stops at", "Faces", does, &mut b.snaps.face);
            let does = "A height or a gap stops where a player or a vehicle just fits, or can just jump it";
            land::tick(ui, "brush-snap-gauge", "And where", "Things fit", does, &mut b.snaps.gauge);
        }
        if let Some(grid) = b.doc().map(|d| d.grid).filter(|_| self.open[0]) {
            let steps = GRIDS.map(|g| format!("{g} units"));
            let names = steps.each_ref().map(String::as_str);
            let now = GRIDS.iter().position(|g| *g == grid).unwrap_or(GRIDS.len());
            if let Some(n) = land::one_of(ui, "blockout-grid", Tip::new("Grid", "The steps brushes are drawn in. 100 units are one of the world's"), &names, now) {
                cx.app.blockout_set_grid(GRIDS[n]);
            }
        }
        if let Some(line) = cx.app.blockout.live.line() {
            land::say(ui, Level::Warning, &line);
        }
        #[cfg(not(feature = "native"))]
        ground::building(cx);
        let mut leave = false;
        land::acts(ui, |w| {
            let half = land::half(w);
            try_it(cx, half);
            ui.same_line_with_spacing(0.0, space::WORD);
            leave = Button::new("blockout-leave", "Leave block-out", "Puts the grid and this pane away. The brushes stay").width(half).show(ui);
        });
        if leave {
            cx.app.blockout_toggle(false);
        }
    }

    fn picked(&mut self, cx: &mut Cx<'_, '_>, s: &Settings) {
        let ui = cx.ui;
        let id = s.id.as_str();
        form::band(ui, "brush", id, &made_as(s), &mut self.open[1]);
        if self.open[1] {
            let on = usize::from(s.form == Form::Cut);
            if let Some(n) = land::one_of(ui, "brush-form", Tip::new("It is", "Solid, or a hole in what it stands in"), &["Solid", "A cut"], on) {
                cx.app.blockout_set_form(id, if n == 1 { Form::Cut } else { Form::Structure });
            }
            if let Some(m) = material(ui, "brush-material", Tip::new("Made of", "The material of every face"), &s.material) {
                cx.app.blockout_set_material(id, &m);
            }
            for (axis, name) in ["Length", "Width", "Height"].into_iter().enumerate() {
                let sizes = bench::size_options(s.grid, s.size[axis]);
                let words: Vec<String> = sizes.iter().map(|v| format!("{v} units")).collect();
                let names: Vec<&str> = words.iter().map(String::as_str).collect();
                let on = sizes.iter().position(|v| *v == s.size[axis]).unwrap_or(sizes.len());
                let tip = Tip::new(name, "In steps of the grid. Its faces can be dragged in the picture too");
                if let Some(n) = land::one_of(ui, &format!("brush-size-{axis}"), tip, &names, on) {
                    cx.app.blockout_set_size(id, axis, sizes[n]);
                }
            }
            group(cx, s);
        }
        form::band(ui, "brush-faces", "Each kind of face", "", &mut self.open[2]);
        if self.open[2] {
            for (role, now) in &s.faces {
                let name = capital(role);
                if let Some(m) = material(ui, &format!("brush-face-{role}"), Tip::new(&name, "The material of these faces alone"), now) {
                    cx.app.blockout_set_face_material(id, role, &m);
                }
            }
        }
        if !s.verdicts.is_empty() {
            let bad = s.verdicts.iter().filter(|v| v.ok == Some(false)).count();
            let note = if bad == 0 { String::new() } else { format!("{bad} do not fit") };
            form::band(ui, "brush-checks", "How it measures up", &note, &mut self.open[3]);
            if self.open[3] {
                for v in &s.verdicts {
                    land::say(ui, v.ok.map_or(Level::Info, |ok| if ok { Level::Done } else { Level::Warning }), &v.row);
                }
            }
        }
        #[cfg(feature = "native")]
        self.cards(cx, s);
    }

    /// The reference cards for a brush of its kind.
    #[cfg(feature = "native")]
    fn cards(&mut self, cx: &mut Cx<'_, '_>, s: &Settings) {
        let ui = cx.ui;
        if !reference::ready(cx.app) {
            return;
        }
        let list = cx.app.reference.applying(&[s.kind.as_str()], true);
        if list.is_empty() {
            return;
        }
        form::band(ui, "brush-cards", "Reference", &list.len().to_string(), &mut self.open[4]);
        for card in list.iter().filter(|_| self.open[4]) {
            let id = format!("brush-card-{}", card.id);
            let row = Row::new(&id, card.name()).list().icon(Icon::Reference).note(cards::kind_name(card.kind));
            if row.does("Opens the card").show(ui).clicked {
                cx.app.reference_open(&card.id);
            }
        }
    }
}

/// What puts the player among the brushes.
#[cfg(feature = "native")]
fn try_it(cx: &mut Cx<'_, '_>, width: f32) {
    let off = bench::play_here_off(cx.app);
    let play = Button::new("brush-play-here", "Play here", "Puts the player where the camera looks, in the running game");
    if play.width(width).off(off).show(cx.ui)
        && let Err(why) = cx.app.blockout_play_here()
    {
        cx.app.error(why);
    }
}

/// What puts the brushes in the level.
#[cfg(not(feature = "native"))]
fn try_it(cx: &mut Cx<'_, '_>, width: f32) {
    let off = cx.app.blockout_build_off();
    let build = Button::new("blockout-build", "Build", "Builds the level again out of your disc, with these brushes in it");
    if build.width(width).off(off).show(cx.ui)
        && let Err(why) = cx.app.blockout_build()
    {
        cx.app.error(why);
    }
}

/// The group a brush is in: they are picked and moved as one.
fn group(cx: &mut Cx<'_, '_>, s: &Settings) {
    let ui = cx.ui;
    let mut names = vec!["None"];
    names.extend(s.groups.iter().map(String::as_str));
    names.push("A new group");
    let on = s.group.as_ref().and_then(|g| s.groups.iter().position(|x| x == g)).map_or(0, |n| n + 1);
    let tip = Tip::new("Group", "Brushes of a group are picked and moved as one");
    match land::one_of(ui, "brush-group", tip, &names, on) {
        Some(0) => cx.app.blockout_set_group(&s.id, None),
        Some(n) if n + 1 == names.len() => cx.app.blockout_new_group(&s.id),
        Some(n) => cx.app.blockout_set_group(&s.id, Some(names[n])),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_says_how_it_is_drawn() {
        for tool in TOOLS {
            assert_eq!(hint(tool).contains("Drag"), !matches!(gesture(tool), Some(Gesture::Click)), "{tool}");
        }
    }

    #[test]
    fn the_pane_is_there_while_the_mode_is_on() {
        let mut app = App::new();
        assert!(!holds(&app));
        app.blockout.on = true;
        assert!(holds(&app));
    }
}
