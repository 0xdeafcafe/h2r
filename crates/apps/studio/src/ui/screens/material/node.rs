//! What is picked in a material of our own, in the Properties pane, and
//! every node's values as a form (docs/apps/studio/design/material.md,
//! "Nodes"). With nothing picked, the material as a whole.

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};
use shader_edit::graph::{Graph, Kind, Look, MAX_FUNCTIONS, MAX_NODES, MAX_TEXTURES, MAX_VALUES, Node, NodeId, Op, Type, Unwired, Value};

use super::sheet::{Sheet, edit};
use super::words;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::field::{self, Change, Combo, Number, TagField, TagHit, TextField, Vector, note};
use crate::ui::kit::form::{self, Property, RowHit, band};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

/// The bands of the pane.
const BANDS: usize = 4;

pub(super) struct Side {
    pick: Pick,
    open: [bool; BANDS],
    /// The nodes folded in the form.
    folded: BTreeSet<NodeId>,
}

impl Default for Side {
    fn default() -> Self {
        Self { pick: Pick::default(), open: [true; BANDS], folded: BTreeSet::new() }
    }
}

/// A row in the pane, or in the form where there is room for one.
fn row(ui: &Ui, wide: bool, p: &Property<'_>, field: impl FnOnce(f32)) -> RowHit {
    if wide { p.form(ui, |w, _| field(w)) } else { p.show(ui, |w, _| field(w)) }
}

/// A band, and whether what is under it shows.
fn opens(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool) -> bool {
    band(ui, id, words, note, open);
    *open
}

impl Side {
    /// The Properties pane of graph `id`. `left` is what a disc material it
    /// was made from has that no node does.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, left: &[String]) {
        let ui = cx.ui;
        let _wide = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let picked = sheet.picked();
        match picked.as_slice() {
            [] => self.whole(cx, id, sheet, left),
            [one] => self.one(cx, id, sheet, *one),
            many => several(cx, id, sheet, many.len()),
        }
    }

    /// Every node's values, a section each, from the surface back.
    pub(super) fn form(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet) {
        let ui = cx.ui;
        let graph = sheet.graph.clone();
        form::form(ui, "material-form", || {
            let surface = graph.nodes.iter().filter(|n| n.kind == Kind::Surface);
            for n in surface.chain(graph.nodes.iter().filter(|n| n.kind != Kind::Surface)) {
                let mut open = !self.folded.contains(&n.id);
                let said = if n.name.is_empty() { "" } else { n.kind.label() };
                form::section(ui, &format!("material-form-{}", n.id.0), n.title(), said, &mut open, || {
                    self.settings(cx, id, sheet, n, true);
                    values(cx, id, sheet, n, true);
                });
                if open {
                    self.folded.remove(&n.id);
                } else {
                    self.folded.insert(n.id);
                }
            }
        });
    }

    fn whole(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, left: &[String]) {
        let ui = cx.ui;
        let graph = sheet.graph.clone();
        if opens(ui, "material-whole", "Material", "", &mut self.open[0]) {
            let mut name = graph.name.clone();
            let tip = Tip::new("Name", "What the material is called where it is picked");
            Property { id: "material-name", tip, value: &graph.name, ..Property::default() }.show(ui, |w, _| {
                if TextField::new("material-name-field", tip, "Name", w).show(ui, &mut name) && !name.trim().is_empty() {
                    let action = sheet.typed(id, vec![Op::Rename { name }]);
                    cx.actions.push(action);
                }
            });
            let on = words::COVERS.iter().position(|(c, _)| *c == graph.look.cover).unwrap_or(0);
            let tip = Tip::new("Covers", "Whether what is behind it shows, by its Opacity");
            let change = if graph.look.cover == Look::default().cover { Change::None } else { Change::Everywhere };
            let was = words::COVERS.iter().find(|(c, _)| *c == Look::default().cover).map_or("", |(_, w)| w);
            let hit = Property { id: "material-covers", tip, change, was, value: words::COVERS[on].1, ..Property::default() }.show(ui, |w, _| {
                let names = words::COVERS.map(|(_, w)| w);
                if let Some(n) = Combo::new("material-covers-field", tip, names[on], w).choose(ui, &names, on) {
                    cx.actions.push(edit(id, vec![Op::Look { look: Look { cover: words::COVERS[n].0, ..graph.look } }]));
                }
            });
            if hit.reset {
                cx.actions.push(edit(id, vec![Op::Look { look: Look { cover: Look::default().cover, ..graph.look } }]));
            }
            let tip = Tip::new("Two sided", "Draws the backs of its triangles too");
            Property { id: "material-sides", tip, ..Property::default() }.show(ui, |_, _| {
                let mut on = graph.look.two_sided;
                if check(ui, "material-sides-field", &tip, &mut on, false, None) {
                    cx.actions.push(edit(id, vec![Op::Look { look: Look { two_sided: on, ..graph.look } }]));
                }
            });
        }
        if !left.is_empty() && opens(ui, "material-left", "Left out of the one it was made from", &left.len().to_string(), &mut self.open[1]) {
            for (n, line) in left.iter().enumerate() {
                Row::new(&format!("material-left-{n}"), line).icon(Icon::Info).does(line).list().show(ui);
            }
        }
        self.limits(ui, &graph);
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, at: NodeId) {
        let ui = cx.ui;
        let graph = sheet.graph.clone();
        let Some(n) = graph.node(at) else { return };
        if opens(ui, "node-about", n.kind.label(), "", &mut self.open[0]) {
            let mut name = n.name.clone();
            let tip = Tip::new("Name", "What this node is called. With none it has its kind's");
            Property { id: "node-name", tip, value: n.title(), ..Property::default() }.show(ui, |w, _| {
                if TextField::new("node-name-field", tip, n.kind.label(), w).show(ui, &mut name) {
                    let action = sheet.typed(id, vec![Op::Name { node: at, name }]);
                    cx.actions.push(action);
                }
            });
            words_in(ui, n.kind.about());
            self.settings(cx, id, sheet, n, false);
        }
        if !n.kind.inputs().is_empty() && opens(ui, "node-values", "Values", "", &mut self.open[1]) {
            values(cx, id, sheet, n, false);
        }
        let users: Vec<_> = graph.wires.iter().filter(|w| w.from.node == at).collect();
        if n.kind != Kind::Surface && opens(ui, "node-users", "Used by", &users.len().to_string(), &mut self.open[2]) {
            for (i, w) in users.iter().enumerate() {
                let Some(to) = graph.node(w.to.node) else { continue };
                let port = to.kind.input(&w.to.port).map_or("", |p| p.label);
                if Row::new(&format!("node-user-{i}"), to.title()).icon(words::icon(&to.kind)).note(port).does("Picks it").show(ui).clicked {
                    sheet.go(to.id);
                }
            }
            if users.is_empty() {
                words_in(ui, "Nothing uses it yet");
            }
        }
        self.limits(ui, &graph);
    }

    /// What a node is set to that is no value: its picture, its shape.
    fn settings(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, n: &Node, wide: bool) {
        let ui = cx.ui;
        let mut to: Option<Kind> = None;
        if let Some(path) = n.kind.picture() {
            let key = format!("node-{}-picture", n.id.0);
            let list = format!("##{key}-list");
            let doc = cx.app.shown_tags();
            let missing = !path.is_empty() && !doc.tags().is_empty() && !doc.tags().iter().any(|t| t.group == words::BITM && t.name == path);
            let tip = Tip::new("Picture", "The bitmap it reads").note(path);
            let mut hit = None;
            let mut picked = None;
            row(ui, wide, &Property { id: &key, tip, value: path, ..Property::default() }, |w| {
                let field = TagField { id: &key, tip, icon: Icon::Picture, path, class: "bitm", missing, takes: &["bitm"], width: w, change: Change::None, off: None };
                ui.group(|| hit = field.show(ui));
                if hit == Some(TagHit::Pick) {
                    self.pick.open(ui, &list);
                }
                picked = self.pick.show(ui, doc, &list, &[words::BITM], path);
            });
            let path = match hit {
                Some(TagHit::Open) => {
                    super::open_tag(cx.app, words::BITM, path, cx.actions);
                    None
                }
                Some(TagHit::Clear) => Some(String::new()),
                Some(TagHit::Drop(path)) => Some(path),
                _ => picked,
            };
            to = path.map(|p| words::with_picture(&n.kind, &p));
        }
        if let Some((name, does, options, on)) = words::choice(&n.kind) {
            let key = format!("node-{}-choice", n.id.0);
            let tip = Tip::new(name, does);
            row(ui, wide, &Property { id: &key, tip, value: options[on], ..Property::default() }, |w| {
                if let Some(chosen) = Combo::new(&key, tip, options[on], w).choose(ui, options, on) {
                    to = Some(words::chosen(&n.kind, chosen));
                }
            });
        }
        if let Kind::Object { function } = &n.kind {
            let key = format!("node-{}-function", n.id.0);
            let tip = Tip::new("Value", "The object's own value by its name, as primary_ammunition is a weapon's rounds");
            row(ui, wide, &Property { id: &key, tip, value: function, ..Property::default() }, |w| {
                let mut typed = function.clone();
                if TextField::new(&key, tip, "primary_ammunition", w).show(ui, &mut typed) {
                    let action = sheet.typed(id, vec![Op::Settings { node: n.id, kind: Kind::Object { function: typed } }]);
                    cx.actions.push(action);
                }
            });
        }
        if let Some(kind) = to {
            cx.actions.push(edit(id, vec![Op::Settings { node: n.id, kind }]));
        }
    }

    fn limits(&mut self, ui: &Ui, graph: &Graph) {
        if !opens(ui, "material-limits", "Limits", "", &mut self.open[3]) {
            return;
        }
        let functions: BTreeSet<&str> = graph.nodes.iter().filter_map(|n| if let Kind::Object { function } = &n.kind { Some(function.as_str()) } else { None }).collect();
        for (id, name, does, has, most) in [
            ("nodes", "Nodes", "A material holds this many", graph.nodes.len(), MAX_NODES),
            ("pictures", "Pictures", "One that two nodes share counts once", words::pictures_of(graph), MAX_TEXTURES),
            ("values", "Values", "The numbers and colours no line feeds", graph.slots().len(), MAX_VALUES),
            ("functions", "Object values", "Values of the object it reads by name", functions.len(), MAX_FUNCTIONS),
        ] {
            Property { id, tip: Tip::new(name, does), ..Property::default() }.show(ui, |_, _| note(ui, &format!("{has} of {most}")));
        }
    }
}

/// The values a node takes: what feeds each, or its own.
fn values(cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, n: &Node, wide: bool) {
    let ui = cx.ui;
    let graph = sheet.graph.clone();
    for port in n.kind.inputs() {
        let key = format!("node-{}-{}", n.id.0, port.id);
        let source = graph.source(n.id, port.id);
        let now = n.value(port.id);
        let usual = if let Unwired::Value(v) = port.unwired { Some(v) } else { None };
        let change = if source.is_none() && now != usual { Change::Everywhere } else { Change::None };
        let was = usual.map(words::value).unwrap_or_default();
        let said = now.map(words::value).unwrap_or_default();
        let does = format!("Takes {}", port.ty.label());
        let tip = Tip::new(port.label, &does);
        let property = Property { id: &key, tip, change, was: &was, value: &said, ..Property::default() };
        let mut set = None;
        let mut go = None;
        let hit = row(ui, wide, &property, |w| match (source, now) {
            (Some(end), _) => {
                let words = words::from(&graph, end);
                if Button::new(&format!("{key}-from"), &words, "Picks the node it comes from").tone(Tone::Link).show(ui) {
                    go = Some(end.node);
                }
            }
            (None, Some(Value::Number(mut v))) => {
                if Number::new(&format!("{key}-n"), tip, w).step(0.01, 2).change(change).show(ui, &mut v) {
                    set = Some(Value::Number(v));
                }
            }
            (None, Some(Value::Uv(mut v))) => {
                let field = Vector { id: &key, tip, width: w, speed: 0.01, decimals: 2, unit: "", steers: false, change, off: None };
                if field.show(ui, &mut v).changed {
                    set = Some(Value::Uv(v));
                }
            }
            (None, Some(Value::Colour(mut c))) => {
                if field::colour(ui, &key, tip, &mut c, w, change, None) {
                    set = Some(Value::Colour(c));
                }
            }
            (None, None) => note(ui, if port.unwired == Unwired::ModelUv { "Where the model puts it" } else { "The model's own" }),
        });
        if let Some(node) = go {
            sheet.go(node);
        }
        let set = set.or_else(|| hit.copied.as_deref().and_then(|text| read(port.ty, text)).filter(|_| source.is_none()));
        if let Some(value) = set {
            let action = sheet.typed(id, vec![Op::Value { node: n.id, input: port.id.to_owned(), value }]);
            cx.actions.push(action);
        } else if hit.reset {
            cx.actions.push(edit(id, vec![Op::Reset { node: n.id, input: port.id.to_owned() }]));
        }
    }
}

/// A value another row carried here, as [`words::value`] says it.
fn read(ty: Type, text: &str) -> Option<Value> {
    match ty {
        Type::Number => text.parse().ok().filter(|v: &f32| v.is_finite()).map(Value::Number),
        Type::Uv => {
            let (x, y) = text.split_once('\u{d7}')?;
            Some(Value::Uv([x.trim().parse().ok()?, y.trim().parse().ok()?]))
        }
        Type::Colour => {
            let n = u32::from_str_radix(text.strip_prefix('#')?, 16).ok()?;
            Some(Value::Colour([16, 8, 0].map(|by| ((n >> by) & 0xff) as f32 / 255.0)))
        }
        Type::Direction => None,
    }
}

/// Several nodes: how many, and what is done to them together.
fn several(cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, count: usize) {
    let ui = cx.ui;
    words_in(ui, &format!("{count} nodes are picked"));
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    if Button::new("nodes-duplicate", "Duplicate", "A copy of each, beside them").icon(Icon::Duplicate).show(ui) {
        sheet.duplicate(cx.app, id, cx.actions);
    }
    ui.same_line_with_spacing(0.0, space::ICON);
    if Button::new("nodes-group", "Group", "Frames them together under a name").icon(Icon::Group).show(ui) {
        sheet.group(id, cx.actions);
    }
    ui.same_line_with_spacing(0.0, space::ICON);
    if Button::new("nodes-delete", "Delete", "Takes them out, with their lines").icon(Icon::Delete).show(ui) {
        sheet.delete(id, cx.actions);
    }
}

/// A line of dim words across the pane.
pub(super) fn words_in(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    ui.set_cursor_screen_pos([x + space::EDGE, y]);
    {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + room.max(40.0));
        ui.text_disabled(words);
    }
    end_at(ui, [x, (ui.item_rect_max()[1] + space::ICON).max(y + size::ROW)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_carried_to_another_row_reads_back_as_it_was_said() {
        for v in [Value::Number(0.25), Value::Uv([4.0, -1.5]), Value::Colour([1.0, 0.0, 0.2])] {
            assert_eq!(read(v.ty(), &words::value(v)), Some(v));
        }
        assert_eq!(read(Type::Number, "#ff0000"), None);
        assert_eq!(read(Type::Direction, "1"), None);
    }
}
