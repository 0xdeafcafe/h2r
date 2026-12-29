//! The edges a slice left open, in Properties (docs/apps/studio/
//! whole-levels.md, "Open edges"): a row for each with what closes it, and
//! what is tried before it is kept. The gold lines and the keys are
//! `viewport::edges_tool`'s.

use dear_imgui_rs::Ui;

use super::{land, parts, properties};
use crate::app::App;
use crate::app::standing::edges::{Joining, Opening};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Len, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, RowHit};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words::thousands;
use crate::ui::shell::Cx;
use crate::viewport::edges_tool::{Ask, EDGE};

/// The largest have a row, and the rest once they are asked for.
const FEW: usize = 12;
/// What a surface wears when it takes what is beside its edge.
const BESIDE: &str = "As beside it";

/// What the pane keeps between frames.
pub(super) struct OpenEdges {
    open: [bool; 2],
    all: bool,
}

impl Default for OpenEdges {
    fn default() -> Self {
        Self { open: [true; 2], all: false }
    }
}

/// "1 does not meet", "6 do not meet".
fn left(n: usize) -> String {
    match n {
        0 => "every edge meets".to_owned(),
        1 => "1 does not meet".to_owned(),
        n => format!("{} do not meet", thousands(n)),
    }
}

/// What the chip at the foot of the picture says of what is selected, while
/// it has open edges or one is tried.
pub(super) fn chip(app: &App) -> Option<(String, String)> {
    if let Some(j) = app.standing.joining() {
        return Some((j.name().to_owned(), format!("{} faces", thousands(j.faces.len()))));
    }
    let s = app.session.selected_stood()?;
    let said = match app.standing.openings(s.id)?.len() {
        0 => return None,
        1 => "1 edge does not meet".to_owned(),
        n => format!("{} edges do not meet", thousands(n)),
    };
    Some((s.name.clone(), said))
}

/// What the keys do while one is tried.
pub(super) fn hint(app: &App) -> Option<String> {
    let j = app.standing.joining()?;
    Some(format!("Return keeps the {}. Escape puts it back. Tab goes to the next edge that is open.", j.name().to_lowercase()))
}

/// Keeps the list to what stands there, and does what a key of the picture
/// asked for.
pub(super) fn follow(cx: &mut Cx<'_, '_>) {
    if let Some(id) = cx.app.session.selected_stood().map(|s| s.id) {
        cx.app.follow_openings(id);
    }
    cx.studio.viewport.tools.edges.hot = None;
    if let Some(ask) = cx.studio.viewport.tools.edges.asked() {
        answer(cx, ask);
    }
}

fn answer(cx: &mut Cx<'_, '_>, ask: Ask) {
    let done = match ask {
        Ask::Keep => cx.app.keep_join().map(drop),
        Ask::Next => cx.app.next_join(),
        Ask::Back => {
            cx.app.drop_join();
            Ok(())
        }
    };
    if let Err(why) = done {
        cx.app.info(why);
    }
}

/// A row `high` tall with something to press at its right end, `name` and what
/// it does.
pub(super) fn row_with(ui: &Ui, row: Row<'_>, high: f32, id: &str, [name, does]: [&str; 2]) -> (RowHit, bool) {
    let link = format!("{id}-act");
    let button = Button::new(&link, name, does).tone(Tone::Link).beside_field();
    let (mut hit, mut pressed) = (RowHit::default(), false);
    let wide = button.natural(ui);
    let ends = [Len::REST, Len::Is(wide + space::EDGE)];
    layout::across(ui, [ui.content_region_avail()[0], high], &ends, space::word(), |n, cell| match n {
        0 => hit = row.pitch(high).show_width(ui, cell.width()),
        _ => {
            cell.stick(Stick::Left, [wide, size::field()]).draw(ui, |_| pressed = button.show(ui));
        }
    });
    (hit, pressed)
}

impl OpenEdges {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u32) {
        if let Some(j) = cx.app.standing.joining().filter(|j| j.from.0 == id).cloned() {
            return self.trying(cx, &j);
        }
        let Some(all) = cx.app.standing.openings(id).map(<[Opening]>::to_vec) else { return };
        let sliced = cx.app.standing.get(id).is_some_and(|p| !p.cuts.is_empty());
        if !sliced {
            return;
        }
        let ui = cx.ui;
        form::band(ui, "edges", "Open edges", &left(all.len()), &mut self.open[0]);
        if !self.open[0] || all.is_empty() {
            return;
        }
        let shown = if self.all { all.len() } else { all.len().min(FEW) };
        for o in &all[..shown] {
            opening(cx, id, o);
        }
        if shown < all.len()
            && Row::new("edges-all", &format!("Show all {}", thousands(all.len()))).list().link().does("Shows the rest of them here").show(ui).clicked
        {
            self.all = true;
        }
        let edges = &mut cx.studio.viewport.tools.edges;
        let mut shows = !edges.hidden;
        let tip = Tip::new("Show them", "Draws a gold line along each open edge");
        if (Property { id: "edges-shown", tip, ..Property::default() }).tick_says(ui, &mut shows, "in the picture") {
            edges.hidden = !shows;
        }
    }

    /// What is tried: what it is, what its faces wear, and the way out.
    fn trying(&mut self, cx: &mut Cx<'_, '_>, j: &Joining) {
        let ui = cx.ui;
        form::band(ui, "join", j.name(), "not kept yet", &mut self.open[0]);
        if self.open[0] {
            properties::shown(ui, "join-between", Tip::new(if j.to.is_some() { "Between" } else { "In" }, "What its edges are of"), &j.of);
            if let Some(to) = j.to {
                let up = if to.up.abs() < 0.05 { String::new() } else { format!(", {:.1} {}", to.up.abs(), if to.up > 0.0 { "up" } else { "down" }) };
                properties::shown(ui, "join-apart", Tip::new("Apart", "How far it is between the two edges at the nearest").note("World units"), &format!("{:.1} units{up}", to.apart));
            }
            let words = format!("{} in {}", thousands(j.faces.len()), if j.materials() == 1 { "1 material".to_owned() } else { format!("{} materials", j.materials()) });
            properties::shown(ui, "join-faces", Tip::new("New faces", "Drawn and solid, in a thing of their own"), &words);
            let mut ask = None;
            land::action_row(ui, |w, buttons| {
                let each = land::half(w);
                let keep = Button::new("join-keep", "Keep it", "Stands it in the map as a thing of its own").tone(Tone::Primary).key(Bound::Own("Return"));
                if buttons.show(keep.width(each)) {
                    ask = Some(Ask::Keep);
                }
                if buttons.show(Button::new("join-back", "Put it back", "Leaves the edge open").key(Bound::Own("Esc")).width(each)) {
                    ask = Some(Ask::Back);
                }
            });
            if let Some(ask) = ask {
                answer(cx, ask);
            }
        }
        form::band(ui, "join-surface", "Surface", "", &mut self.open[1]);
        if self.open[1] {
            surface(cx, j);
        }
        let open = cx.app.standing.openings(j.from.0).unwrap_or_default().iter().filter(|o| o.line != j.from.1).count();
        if open == 0 {
            return land::say(ui, Level::Done, "No other edge of it is open");
        }
        let words = if open == 1 { "1 edge still open".to_owned() } else { format!("{} edges still open", thousands(open)) };
        let row = Row::new("join-left", &words).list().icon(Level::Info.icon()).does("Edges of the same thing that meet nothing yet");
        let (_, next) = row_with(ui, row, size::row(), "join-left", ["Next one", "Puts this one back and tries the next open edge. The key is Tab"]);
        if next {
            answer(cx, Ask::Next);
        }
    }
}

fn opening(cx: &mut Cx<'_, '_>, id: u32, o: &Opening) {
    let ui = cx.ui;
    let [wide, high] = o.size;
    let row_id = format!("edge-{}", o.line);
    let words = format!("Opening, {wide:.1} \u{d7} {high:.1}");
    let note = o.near.map_or_else(|| "nothing near".to_owned(), |near| format!("{:.1} apart", near.apart));
    let [r, g, b, _] = EDGE;
    let row = Row::new(&row_id, &words).list().swatch([r, g, b]).note(&note).does("Goes to it in the picture");
    let act = match o.near {
        Some(_) => ["Bridge", "Shows faces from this edge to the nearest one, before they are kept"],
        None => ["Fill", "Shows faces over this opening, before they are kept"],
    };
    let (hit, pressed) = row_with(ui, row, size::row(), &row_id, act);
    if hit.at.hovered || hit.at.focused {
        cx.studio.viewport.tools.edges.hot = Some(o.line);
    }
    if hit.clicked || hit.opened {
        parts::go_to(cx.app, o.at.middle(), wide.max(high));
    }
    let mut ask = pressed.then_some(o.near.is_none());
    if let Some(_menu) = menu::context(ui, &row_id, &hit.at) {
        let off = o.near.is_none().then_some("Nothing is near this edge");
        if MenuRow::new("edge-bridge", "Bridge").icon(Icon::Bridge).does("Shows faces from this edge to the nearest one").off(off).show(ui) {
            ask = Some(false);
        }
        if MenuRow::new("edge-fill", "Fill").icon(Icon::Fill).does("Shows faces over this opening").show(ui) {
            ask = Some(true);
        }
    }
    if let Some(fills) = ask && let Err(why) = cx.app.try_join(id, o.line, fills) {
        cx.app.info(why);
    }
}

fn surface(cx: &mut Cx<'_, '_>, j: &Joining) {
    let ui = cx.ui;
    let mut to = j.surface.clone();
    let mut words = vec![BESIDE];
    words.extend(j.wears.iter().map(|w| w.name()));
    let on = to.wear.as_ref().and_then(|wear| j.wears.iter().position(|w| w == wear)).map_or(0, |n| n + 1);
    if let Some(n) = land::choice(ui, "join-material", Tip::new("Material", "What the new faces wear, of what is beside their edges"), &words, on) {
        to.wear = n.checked_sub(1).and_then(|n| j.wears.get(n)).cloned();
    }
    let tip = Tip::new("Texture size", "How large the picture is on them, 1 as it is beside them");
    land::number(ui, "join-size", tip, 1.0, &mut to.size, |n| n.ends([0.1, 10.0]).step(0.01, 2).unit("\u{d7}"));
    let tip = Tip::new("Texture turn", "How far the picture is turned on them").note("Degrees");
    land::number(ui, "join-turn", tip, 0.0, &mut to.turn, |n| n.ends([0.0, 360.0]).step(0.5, 1).unit("\u{b0}"));
    if to != j.surface && let Err(why) = cx.app.dress_join(to) {
        cx.app.info(why);
    }
}

/// The light on what stands there, and the way to bake it.
pub(super) fn light(cx: &mut Cx<'_, '_>) {
    let row = Row::new("structure-light", "Light").list().icon(Icon::Light).note("Flat until baked").does("New faces are lit evenly until the level's light is baked");
    let (_, pressed) = row_with(cx.ui, row, size::row(), "structure-light", ["Open Light", "Takes the Light tool, which bakes it"]);
    if pressed && let Err(why) = cx.app.take_world_tool(WorldTool::Light) {
        cx.app.info(why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_of_open_edges_reads_as_a_sentence() {
        assert_eq!([0, 1, 6].map(left), ["every edge meets", "1 does not meet", "6 do not meet"]);
    }
}
