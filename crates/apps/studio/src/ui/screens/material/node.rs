//! What is picked in a material of our own, in the Properties pane, and
//! every node's values as a form (docs/apps/studio/design/material.md,
//! "Nodes"). With nothing picked, the material as a whole.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;
use shader_edit::graph::{Graph, Kind, Look, MAX_FUNCTIONS, MAX_NODES, MAX_TEXTURES, MAX_VALUES, Node, NodeId, Op, Type, Unwired, Value};

use super::preview::Preview;
use super::sheet::{Sheet, edit, pulse};
use super::words;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::field::{self, Change, Combo, Limit, Number, TagField, TagHit, TextField, Vector, note};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
pub(super) use crate::ui::screens::parts::words_in;
use crate::ui::screens::parts::{opens, row};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

/// The bands of the pane.
const BANDS: usize = 7;

pub(super) struct Side {
    pick: Pick,
    open: [bool; BANDS],
    /// The nodes folded in the form.
    folded: BTreeSet<NodeId>,
    name: Option<Draft<(u64, Option<NodeId>, String)>>,
}

impl Default for Side {
    fn default() -> Self {
        Self { pick: Pick::default(), open: [true, true, true, true, true, false, true], folded: BTreeSet::new(), name: None }
    }
}

impl Side {
    /// The Properties pane of graph `id`. `left` is what a disc material it
    /// was made from has that no node does.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, left: &[String], preview: &mut Preview) {
        let picked = sheet.picked();
        match picked.as_slice() {
            [] => self.whole(cx, id, sheet, left, preview),
            [one] => self.one(cx, id, sheet, *one, preview),
            many => several(cx, id, sheet, many.len()),
        }
    }

    /// Every node's values, a section each, from the surface back.
    pub(super) fn form(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet) {
        let ui = cx.ui;
        let graph = sheet.graph.clone();
        form::page(ui, "material-form", || {
            let surface = graph.nodes.iter().filter(|n| n.kind == Kind::Surface);
            for n in surface.chain(graph.nodes.iter().filter(|n| n.kind != Kind::Surface)) {
                let mut open = !self.folded.contains(&n.id);
                let said = if n.name.is_empty() { "" } else { n.kind.label() };
                form::section(ui, &format!("material-form-{}", n.id.0), n.title(), said, &mut open, || {
                    self.fields(cx, id, sheet, n, true);
                });
                if open {
                    self.folded.remove(&n.id);
                } else {
                    self.folded.insert(n.id);
                }
            }
        });
    }

    fn name(&mut self, cx: &mut Cx<'_, '_>, graph: u64, node: Option<NodeId>, before: &str, hint: &str) {
        let ui = cx.ui;
        let key = (graph, node, before.to_owned());
        if self.name.as_ref().is_none_or(|draft| draft.of != key) {
            self.name = Some(Draft::new(key, before).unfocused());
        }
        let tip = Tip::new("Name", "Return keeps it. Escape puts it back");
        let (id, field_id) = if node.is_some() {
            ("node-name", "node-name-field")
        } else {
            ("material-name", "material-name-field")
        };
        let change = if node.is_some() && !before.is_empty() { Change::Everywhere } else { Change::None };
        let value = if before.is_empty() { hint } else { before };
        let hit = Property { id, tip, value, was: hint, change, ..Property::default() }.show(ui, |w, label| {
            let draft = self.name.as_mut().expect("material name draft");
            let field = TextField::new(field_id, tip, hint, w);
            let done = draft.show_checked(ui, field, |name| {
                let name = name.to_owned();
                let op = match node {
                    Some(node) => Op::Name { node, name },
                    None => Op::Rename { name },
                };
                cx.app.shader_graphs.edit(graph, &[op], None).map(drop)
            });
            if rename::focused(ui) || rename::requested(ui, label) {
                draft.focus();
            }
            if done.is_some() {
                self.name = None;
            }
        });
        if let Some(node) = node && hit.reset {
            cx.actions.push(edit(graph, vec![Op::Name { node, name: String::new() }]));
            self.name = None;
        }
    }

    fn whole(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, left: &[String], preview: &mut Preview) {
        let ui = cx.ui;
        let graph = sheet.graph.clone();
        if opens(ui, "material-whole", "Material", "", &mut self.open[0]) {
            self.name(cx, id, None, &graph.name, "Name");
        }
        self.surface(cx, id, &graph);
        if !left.is_empty() && opens(ui, "material-left", "Left out of the one it was made from", &left.len().to_string(), &mut self.open[1]) {
            for (n, line) in left.iter().enumerate() {
                Row::new(&format!("material-left-{n}"), line).icon(Icon::Info).does(line).list().show(ui);
            }
        }
        self.part_list(ui, preview);
        self.limits(ui, sheet);
        self.game(ui, false);
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, at: NodeId, preview: &mut Preview) {
        let ui = cx.ui;
        let graph = sheet.graph.clone();
        let Some(n) = graph.node(at) else { return };
        let moving = matches!(n.kind, Kind::Pulse { .. });
        layout::column(ui, |column| {
            if !moving {
                column.put(|_| self.name(cx, id, Some(at), &n.name, n.kind.label()));
                column.put(|_| {
                    let tip = Tip::new("What it does", "What this kind of node does");
                    Property { id: "node-about", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                        field::Shown::new("node-description", tip, n.kind.about(), w).show(ui);
                    });
                });
            }
            if sheet.pick_picture == Some(at) {
                self.open[1] = true;
            }
            if column.put(|_| opens(ui, "node-values", "Values", "", &mut self.open[1])) {
                if moving {
                    column.put(|_| self.name(cx, id, Some(at), &n.name, n.kind.label()));
                }
                column.put(|_| self.fields(cx, id, sheet, n, false));
                if moving {
                    column.space(space::GROUP);
                    column.put(|width| {
                        if sheet.built.old.is_some() || n.off {
                            words_in(ui, "The current pulse is not in the preview");
                        } else if let Some(time) = pulse(ui, width, &graph, n, preview.seconds) {
                            preview.seconds = time;
                            preview.playing = false;
                        }
                    });
                }
            }
            if matches!(n.kind, Kind::Tint) {
                column.put(|_| self.game(ui, true));
            }
            if n.kind != Kind::Surface {
                column.put(|_| self.used_by(ui, &graph, at, sheet));
            }
            if moving || n.kind == Kind::Surface {
                column.put(|_| self.surface(cx, id, &graph));
            }
            column.put(|_| self.part_list(ui, preview));
            column.put(|_| self.limits(ui, sheet));
            if !matches!(n.kind, Kind::Tint) {
                column.put(|_| self.game(ui, false));
            }
        });
    }

    fn part_list(&mut self, ui: &Ui, preview: &mut Preview) {
        let Some(count) = preview.part_count() else { return };
        let note = crate::app::frame::plural(count, "part", "parts");
        if opens(ui, "material-parts", "Used by", &note, &mut self.open[5]) {
            for (material, name) in preview.materials() {
                let key = format!("material-use-{material}");
                if Row::new(&key, &name).icon(Icon::Material)
                    .does("Preview this material here alone. Press again to show it on every part").show(ui).clicked
                {
                    preview.choose_part(material);
                }
            }
        }
    }

    fn game(&mut self, ui: &Ui, driver: bool) {
        const WHY: &str = "The game cannot load a material graph. Changes appear in the Studio preview only.";
        let title = if driver { "In the running game" } else { "In the game" };
        if !opens(ui, "material-game", title, "", &mut self.open[6]) {
            return;
        }
        if driver {
            for (id, name, value) in [("material-driver", "Changed by", "Nothing"), ("material-alias", "As", "No name")] {
                let tip = Tip::new(name, WHY);
                Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                    Combo::new(id, tip, value, w).off(Some(WHY)).choose(ui, &[value], 0);
                });
            }
        } else {
            let tip = Tip::new("Replaces", WHY);
            Property { id: "material-replaces", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                let field = TagField {
                    id: "material-replacement", tip, icon: Icon::Material, path: "", class: "shad",
                    missing: false, takes: &["shad"], width: w, change: Change::None, off: Some(WHY),
                };
                let blocked = field::PaletteActions { open_off: Some(WHY), clear_off: Some(WHY) };
                let _ = field.choose_palette(ui, "None", &["None"], 0, blocked);
            });
        }
        let tip = Tip::new("Last change", WHY);
        Property { id: "material-last-change", tip, fixed: true, off: Some(WHY), ..Property::default() }.show(ui, |w, _| {
            field::Shown::new("material-last-change", tip, "Not sent", w).show(ui);
        });
        words_in(ui, WHY);
    }

    fn used_by(&mut self, ui: &Ui, graph: &Graph, at: NodeId, sheet: &mut Sheet) {
        let users: Vec<_> = graph.wires.iter().filter(|w| w.from.node == at).collect();
        if opens(ui, "node-users", "Feeds", &users.len().to_string(), &mut self.open[2]) {
            for (i, w) in users.iter().enumerate() {
                let Some(to) = graph.node(w.to.node) else { continue };
                let port = to.kind.input(&w.to.port).map_or("", |p| p.label);
                if Row::new(&format!("node-user-{i}"), to.title()).icon(words::icon(&to.kind))
                    .note(port).does("Picks it").pitch(size::TABLE_ROW).show(ui).clicked
                {
                    sheet.go(to.id);
                }
            }
            if users.is_empty() {
                words_in(ui, "Nothing uses it yet");
            }
        }
    }

    /// A node’s picture, inputs and other settings in their reading order.
    fn fields(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, n: &Node, wide: bool) {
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
                ui.group(|| hit = field.show_named(ui, words::leaf(path)));
                if hit == Some(TagHit::Pick) || sheet.pick_picture == Some(n.id) {
                    sheet.pick_picture = None;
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
            values(cx, id, sheet, n, wide);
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
        if n.kind.picture().is_none() {
            values(cx, id, sheet, n, wide);
        }
        if let Some(kind) = to {
            cx.actions.push(edit(id, vec![Op::Settings { node: n.id, kind }]));
        }
    }

    fn surface(&mut self, cx: &mut Cx<'_, '_>, id: u64, graph: &Graph) {
        let ui = cx.ui;
        if !opens(ui, "material-surface", "Surface", "", &mut self.open[4]) {
            return;
        }
        let on = words::COVERS.iter().position(|(c, _)| *c == graph.look.cover).unwrap_or(0);
        let tip = Tip::new("Cover", "Whether what is behind it shows, by its Opacity");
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
        let tip = Tip::new("Both sides", "Draws the backs of its triangles too");
        Property { id: "material-sides", tip, ..Property::default() }.show(ui, |_, _| {
            let mut on = graph.look.two_sided;
            if check(ui, "material-sides-field", &Tip::new("Draw both", tip.does), &mut on, false, None) {
                cx.actions.push(edit(id, vec![Op::Look { look: Look { two_sided: on, ..graph.look } }]));
            }
        });
    }

    fn limits(&mut self, ui: &Ui, sheet: &Sheet) {
        let Some(cost) = &sheet.cost else { return };
        let title = if sheet.graph.template == Some(shader_edit::graph::Template::Metal) { "Limits" } else { "Cost" };
        if !opens(ui, "material-limits", title, "per draw", &mut self.open[3]) {
            return;
        }
        for (id, name, does, now, most) in [
            ("nodes", "Nodes", "A material holds this many", sheet.graph.nodes.len(), MAX_NODES),
            ("values", "Values", "All occupied slots, including wired inputs", cost.slots, MAX_VALUES),
            ("pictures", "Pictures", "A repeated picture and a clamped copy use separate bindings", cost.pictures, MAX_TEXTURES),
            ("functions", "Object inputs", "Values of the object it reads by name", cost.functions, MAX_FUNCTIONS),
        ] {
            let tip = Tip::new(name, does);
            Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
                Limit { id, tip, now, most, width }.show(ui);
            });
        }
        let passes = if sheet.graph.glows() { ("2 passes", "Surface and glow") } else { ("1 pass", "Surface") };
        for (id, name, value, does) in [
            ("material-cost-passes", passes.0, passes.1, "Draws the surface and, when connected, its glow"),
            ("material-cost-values", "Change a value", "Update values only", "The same program reads the new value"),
            ("material-cost-wires", "Change a wire", "Compile again", "A different program is compiled when the graph changes"),
        ] {
            let tip = Tip::new(name, does);
            Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                field::Shown::new(id, tip, value, w).show(ui);
            });
        }
    }
}

/// Differences from the saved graph, including both ends of a changed wire.
pub(super) fn changes(kept: &Graph, now: &Graph) -> Vec<(Option<NodeId>, String)> {
    let mut list = Vec::new();
    if kept.name != now.name {
        list.push((None, format!("Name: {}", now.name)));
    }
    if kept.look != now.look {
        list.push((now.surface().map(|n| n.id), "Changed surface settings".to_owned()));
    }
    if kept.groups != now.groups {
        list.push((None, "Changed groups".to_owned()));
    }
    for n in &now.nodes {
        let verb = match kept.node(n.id) {
            None => "Added",
            Some(old) if old != n => "Changed",
            Some(_) => continue,
        };
        list.push((Some(n.id), format!("{verb} {}", n.title())));
    }
    for n in kept.nodes.iter().filter(|n| now.node(n.id).is_none()) {
        list.push((None, format!("Removed {}", n.title())));
    }
    for (from, to, verb) in [(kept, now, "Disconnected"), (now, kept, "Connected")] {
        for wire in from.wires.iter().filter(|w| !to.wires.contains(w)) {
            let Some(source) = from.node(wire.from.node) else { continue };
            let Some(target) = from.node(wire.to.node) else { continue };
            let input = target.kind.input(&wire.to.port).map_or("", |p| p.label);
            let line = format!("{verb} {} → {} / {input}", source.title(), target.title());
            list.push((now.node(target.id).map(|n| n.id), line));
        }
    }
    if list.is_empty() && kept != now {
        list.push((None, "Changed the material".to_owned()));
    }
    list
}

pub(super) fn show_changes(cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet) {
    let Ok(open) = cx.app.shader_graphs.get(id) else { return };
    let rows = changes(&open.kept, open.doc.graph());
    if rows.is_empty() {
        words_in(cx.ui, "No unsaved changes");
    }
    for (i, (node, title)) in rows.into_iter().enumerate() {
        if Row::new(&format!("material-change-{i}"), &title).icon(Icon::Material)
            .does("Show this change in Properties").show(cx.ui).clicked {
            if let Some(node) = node {
                sheet.go(node);
            } else {
                sheet.view.pick([]);
            }
            cx.show_pane("properties");
        }
    }
}

pub(super) fn history(cx: &mut Cx<'_, '_>, id: u64) {
    use crate::app::step_words::{LISTED, graph_change};
    use crate::app::{Action, Doc};
    let Ok(open) = cx.app.shader_graphs.get(id) else { return };
    let doc = Doc::Material(id);
    let mut empty = true;
    for undo in [true, false] {
        let steps: Vec<_> = open.doc.changes(undo).take(LISTED).map(|(a, b)| graph_change(a, b)).collect();
        empty &= steps.is_empty();
        for (i, title) in steps.iter().enumerate() {
            let (icon, verb, tip) = if undo {
                (Icon::Undo, "Undo", "Undo up to and including this change")
            } else {
                (Icon::Redo, "Redo", "Redo up to and including this change")
            };
            if Row::new(&format!("material-step-{undo}-{i}"), title).icon(icon)
                .note(verb).does(tip).show(cx.ui).clicked {
                for _ in 0..=i {
                    cx.actions.push(if undo { Action::UndoDoc(doc) } else { Action::RedoDoc(doc) });
                }
            }
        }
    }
    if empty {
        words_in(cx.ui, "No steps in this tab yet");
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
        let mut tip = Tip::new(port.label, &does);
        if port.id == "tint" && source.is_none() && now == Some(Value::Colour(shader_edit::graph::Template::SAND)) {
            tip = tip.note("Sand");
        }
        let property = Property { id: &key, tip, change, was: &was, value: &said, ..Property::default() };
        let mut set = None;
        let mut go = None;
        let hit = row(ui, wide, &property, |w| match (source, now) {
            (Some(end), _) => {
                let words = words::from(&graph, end);
                let input = format!("{key}-from");
                let button = Button::new(&input, &words, "Picks the node it comes from").tone(Tone::Link).beside_field();
                if button.width(button.natural(ui).min(w)).show(ui) {
                    go = Some(end.node);
                }
            }
            (None, Some(Value::Number(mut v))) => {
                let input = format!("{key}-n");
                let edit = Number::new(&input, tip, w).step(0.01, 2).change(change);
                let is_pulse = matches!(&n.kind, Kind::Pulse { .. });
                let fill = match (is_pulse, port.id) {
                    // Display scales leave the graph's allowed values alone.
                    (true, "speed") => Some([0.0, 2.0]),
                    (true, "low" | "high") => Some([0.0, 5.0]),
                    (_, "amount" | "gloss" | "opacity") => Some([0.0, 1.0]),
                    _ => None,
                };
                let mut percent = v * 100.0;
                let changed = if is_pulse && port.id == "offset" && percent.is_finite() {
                    let changed = edit.step(1.0, 2).unit("%").show(ui, &mut percent);
                    v = percent / 100.0;
                    changed
                } else {
                    edit.show_meter(ui, &mut v, fill)
                };
                if changed {
                    set = Some(Value::Number(v));
                }
            }
            (None, Some(Value::Uv(mut v))) => {
                let field = Vector { id: &key, tip, width: w, speed: 0.01, decimals: if port.id == "tiling" { 1 } else { 2 }, unit: "", steers: false, change, off: None };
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
    let buttons = [
        Button::new("nodes-duplicate", "Duplicate", "A copy of each, beside them").icon(Icon::Duplicate),
        Button::new("nodes-group", "Group", "Frames them together under a name").icon(Icon::Group),
        Button::new("nodes-delete", "Delete", "Takes them out, with their lines").icon(Icon::Delete),
    ];
    let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
    layout::column(ui, |column| {
        column.put(|_| words_in(ui, &format!("{count} nodes are picked")));
        column.put(|width| layout::flow(ui, width, [space::ICON, space::GROUP], &sizes, |n, cell| {
            if buttons[n].width(cell.width()).show(ui) {
                match n {
                    0 => sheet.duplicate(cx.app, id, cx.actions),
                    1 => sheet.group(id, cx.actions),
                    _ => sheet.delete(id, cx.actions),
                }
            }
        }));
    });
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
