//! A material as nodes on a sheet (docs/apps/studio/design/material.md,
//! "Joining" and "Nodes"): the graph drawn on the kit's canvas, what is
//! done to it as edits of the document, and its menus.

use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId, Ui};
use shader_edit::canvas;
use shader_edit::graph::{self as sg, Clip, Document, Graph, Kind, Loose, NodeId, Op, Placed, Program, Type, Unwired, Value};

use super::words::{self, Fix, Wrong};
use crate::app::material::MaterialAction;
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::search;
use crate::ui::kit::graph::{Canvas, Dot, End, Group, Hit, Node, Now, On, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, drag};
use crate::ui::kit::words as say;
use crate::ui::shell::Cx;

const MENU: &str = "##material-menu";
const ADD: &str = "##material-add";
/// The list of nodes to add.
const ADD_ROWS: usize = 14;

/// The program that worked last, what it was given and since when it has
/// not been the graph's.
#[derive(Default)]
pub(super) struct Built {
    of: Option<(Arc<Graph>, Option<sg::End>, bool)>,
    pub program: Option<Arc<Program>>,
    pub values: Vec<[f32; 4]>,
    pub old: Option<f64>,
    pub change: Option<&'static str>,
    worked: bool,
}

impl Built {
    pub(super) fn last_good(&self) -> Option<f64> {
        self.old.filter(|_| self.worked)
    }

    /// Makes the program again when the graph is another one. One with an
    /// error in it leaves the last that worked. `now` is the window's time.
    pub(super) fn build(&mut self, graph: &Arc<Graph>, alone: Option<&sg::End>, sound: bool, now: f64) {
        let same = |(g, a, s): &(Arc<Graph>, Option<sg::End>, bool)| (Arc::ptr_eq(g, graph) || g == graph) && a.as_ref() == alone && *s == sound;
        if self.of.as_ref().is_some_and(same) {
            return;
        }
        self.of = Some((graph.clone(), alone.cloned(), sound));
        let made = match alone {
            Some(end) => graph.showing(end).and_then(|g| Ok((g.compile()?, g.values()))),
            None => graph.compile().map(|p| (p, graph.values())),
        };
        match made {
            // The same program again keeps its pipeline and its picture.
            Ok((program, values)) if sound || self.program.is_none() => {
                if self.program.as_deref() != Some(&program) {
                    self.change = Some("Recompile");
                    self.program = Some(Arc::new(program));
                } else if values != self.values {
                    self.change = Some("Value buffer only");
                } else {
                    self.change = Some("No program change");
                }
                self.values = values;
                self.old = (!sound).then_some(now);
                self.worked |= sound;
            }
            _ => self.old = self.old.or(Some(now)),
        }
    }
}

/// What the list of nodes adds one for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Adding {
    at: [f32; 2],
    /// The dot of a wire that was let go over nothing.
    end: Option<End>,
}

/// What a node's rows say, which its description on the canvas borrows.
struct Said {
    does: String,
    /// What each dot is for, and what is there now.
    takes: Vec<(String, String)>,
    gives: Vec<String>,
    wrong: Option<String>,
}

/// One graph on the screen.
pub(super) struct Sheet {
    pub graph: Arc<Graph>,
    tags: u64,
    pub wrong: Vec<Wrong>,
    pub view: View,
    pub built: Built,
    /// The one output the preview shows, with **Show only this**.
    pub alone: Option<sg::End>,
    /// Somebody chose to start from nothing, so the starts are not offered.
    pub begun: bool,
    /// The drag under way, one undo step.
    run: u64,
    /// A field is being typed in or dragged, and `run` stands until it is let go.
    typing: bool,
    /// Nodes numbered from here are picked once they are in the graph.
    coming: Option<u32>,
    /// The group with this node is named once it is in the graph.
    naming: Option<NodeId>,
    menu: Option<(On, [f32; 2])>,
    adding: Option<Adding>,
    typed: String,
    /// The bar asked for the list of nodes. It opens in the document's own
    /// window, where it is drawn.
    wants_add: bool,
    pub pick_picture: Option<NodeId>,
    inventory_find: String,
    focus_find: bool,
    inventory_groups: [bool; words::GROUPS.len()],
    pictures_open: bool,
    pub reveal_limit: Option<NodeId>,
    pub cost: Option<words::Cost>,
}

impl Sheet {
    pub(super) fn new() -> Self {
        Self {
            graph: Arc::new(Graph::new("")),
            tags: 0,
            wrong: Vec::new(),
            view: View::default(),
            built: Built::default(),
            alone: None,
            begun: false,
            run: 0,
            typing: false,
            coming: None,
            naming: None,
            menu: None,
            adding: None,
            typed: String::new(),
            wants_add: false,
            pick_picture: None,
            inventory_find: String::new(),
            focus_find: false,
            inventory_groups: [true, true, false, true, false, false],
            pictures_open: true,
            reveal_limit: None,
            cost: None,
        }
    }

    /// Takes the graph as it is now, and what is wrong with it.
    pub(super) fn follow(&mut self, app: &App, id: u64, now: f64) {
        let Ok(open) = app.shader_graphs.get(id) else { return };
        let doc = app.shown_tags();
        let rev = doc.rev();
        if *open.doc.graph() != *self.graph || self.tags != rev || self.built.of.is_none() {
            self.graph = Arc::new(open.doc.graph().clone());
            self.tags = rev;
            self.wrong = words::wrong(&self.graph, doc);
            let cost = words::cost(&self.graph);
            if cost.excess != self.cost.as_ref().and_then(|c| c.excess.clone()) {
                self.reveal_limit = cost.excess.as_ref().map(|(id, _)| *id);
            }
            self.cost = Some(cost);
        }
        let ids = || self.graph.nodes.iter().map(|n| n.id.0);
        if let Some(from) = self.coming.filter(|from| ids().any(|n| n >= *from)) {
            self.coming = None;
            let new: Vec<u32> = ids().filter(|n| *n >= from).collect();
            self.view.pick(new);
        }
        if let Some(node) = self.naming
            && let Some(i) = self.graph.groups.iter().position(|g| g.nodes.contains(&node))
        {
            self.naming = None;
            let name = self.graph.groups[i].name.clone();
            self.view.name_group(i, &name);
        }
        self.alone = self.alone.take().filter(|end| self.graph.node(end.node).is_some_and(|n| n.kind.output(&end.port).is_some()));
        let sound = self.wrong.iter().all(|w| !w.error);
        // A series of edits can finish before the first frame shows the
        // material. Use the latest valid graph it actually passed through.
        if self.built.of.is_none() && !sound
            && let Some(before) = open.doc.changes(true).map(|(before, _)| before)
                .find(|before| words::wrong(before, doc).iter().all(|w| !w.error))
        {
            self.built.build(&Arc::new(before.clone()), None, true, now);
        }
        self.built.build(&self.graph, self.alone.as_ref(), sound, now);
    }

    pub(super) fn picked(&self) -> Vec<NodeId> {
        self.view.picked.iter().map(|n| NodeId(*n)).collect()
    }

    /// The nodes picked that can be taken out: the surface stays.
    pub(super) fn loose(&self) -> Vec<NodeId> {
        let surface = self.graph.surface().map(|s| s.id);
        self.picked().into_iter().filter(|n| Some(*n) != surface).collect()
    }

    pub(super) fn errors(&self) -> usize {
        self.wrong.iter().filter(|w| w.error).count()
    }

    pub(super) fn add_tool(&mut self, ui: &Ui, off: Option<&str>) {
        let off = off.or_else(|| words::full(&self.graph, &Kind::Number));
        if Tool::new("material-add", Icon::Add, "Add a node", "Opens the list of nodes").key(Bound::Own("Shift+A")).off(off).show(ui) {
            self.wants_add = true;
        }
    }

    pub(super) fn duplicate_delete_tools(&mut self, cx: &mut Cx<'_, '_>, id: u64, off: Option<&str>) {
        let ui = cx.ui;
        let off = off.or_else(|| self.loose().is_empty().then_some("Pick a node first"));
        if Tool::new("material-duplicate", Icon::Duplicate, "Duplicate", "A copy of what is picked, beside it").key(Bound::Own("Cmd+D")).off(off).show(ui) {
            self.duplicate(cx.app, id, cx.actions);
        }
        bar::next(ui);
        if Tool::new("material-delete", Icon::Delete, "Delete", "Takes out what is picked, with its lines").key(Bound::Own("Delete")).off(off).show(ui) {
            self.delete(id, cx.actions);
        }
    }

    pub(super) fn group_tool(&mut self, cx: &mut Cx<'_, '_>, id: u64, off: Option<&str>) {
        let off = off.or_else(|| self.loose().is_empty().then_some("Pick a node first"));
        if Tool::new("material-group", Icon::Group, "Group", "Frames what is picked together, under a name").off(off).show(cx.ui) {
            self.group(id, cx.actions);
        }
    }

    pub(super) fn sort_tool(&mut self, cx: &mut Cx<'_, '_>, id: u64, off: Option<&str>) {
        if Tool::new("material-sort", Icon::Sort, "Put in order", "Lays the nodes out from what feeds to the surface").off(off).show(cx.ui) {
            let nodes = if self.view.picked.len() > 1 { self.picked() } else { Vec::new() };
            cx.actions.push(edit(id, vec![self.graph.tidy(&nodes)]));
        }
    }

    pub(super) fn inventory(&mut self, cx: &mut Cx<'_, '_>, id: u64, preview: &mut super::Preview, form: bool) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let off = if is_new_of(cx.app, id, self) { Some("Choose a start first") } else { form.then_some("Show the graph first") };
        dock.top(size::PANE_TOOLS, |area| {
            bar::pane_bar(ui, "material-inventory-more", area.width(), 2.0 * size::TOOL, |end, _| match end {
                bar::End::Left => {
                    self.add_tool(ui, off);
                    bar::next(ui);
                    self.duplicate_delete_tools(cx, id, off);
                }
                bar::End::Right => {
                    self.group_tool(cx, id, off);
                    bar::next(ui);
                    self.sort_tool(cx, id, off);
                }
            });
        });
        dock.search(|bar| {
            let focus = std::mem::take(&mut self.focus_find);
            let mut draw = || {
                let hint = if form { "Search nodes" } else { "Search nodes (⇧A)" };
                search(ui, "graph-inventory-find", Tip::new("Search nodes", "Shows the nodes with these words"), hint, &mut self.inventory_find, bar.width());
            };
            if focus {
                crate::ui::kit::field::seeking(draw);
            } else {
                draw();
            }
        });
        let graph = self.graph.clone();
        let pictures = preview.small(cx.app, cx.gpu, &graph);
        let query = self.inventory_find.trim().to_lowercase();
        let matches = |words: &str| words.to_lowercase().contains(&query);
        dock.fill(|area| {
            area.scroll(ui, "##graph-inventory", |column| {
                if form {
                    column.put(|width| self.inventory_nodes(cx, &graph, width, &matches));
                } else {
                    column.put(|width| self.catalogue(cx, id, width, off));
                }
                self.inventory_pictures(ui, &graph, &pictures, column, &matches);
            });
        });
    }

    fn catalogue(&mut self, cx: &mut Cx<'_, '_>, id: u64, width: f32, off: Option<&str>) {
        use crate::ui::kit::row::Row;

        let found = sg::find(&self.inventory_find, None);
        let searching = !self.inventory_find.trim().is_empty();
        for (i, title) in words::GROUPS.iter().enumerate() {
            let kinds: Vec<_> = found.iter().filter(|f| words::group(&f.kind) == i).collect();
            if kinds.is_empty() {
                continue;
            }
            if !searching {
                let key = format!("graph-catalogue-group-{i}");
                let open = &mut self.inventory_groups[i];
                let count = kinds.len().to_string();
                let hit = Row::new(&key, title).tree(0, Some(*open)).note(&count)
                    .does("Folds and opens these kinds of node").show_width(cx.ui, width);
                *open = hit.fold.unwrap_or(if hit.clicked { !*open } else { *open });
                if !*open {
                    continue;
                }
            }
            for f in kinds {
                let key = format!("graph-add-{}", f.label);
                let why = off.or_else(|| words::full(&self.graph, &f.kind));
                if Row::new(&key, f.label).icon(words::icon(&f.kind)).tree(1, None)
                    .does(f.about).off(why).show_width(cx.ui, width).clicked {
                    // Append under the leftmost column, clear of pictures and ports.
                    let shapes = self.graph.shapes();
                    let left = shapes.iter().map(|s| s.rect.at[0]).fold(f32::MAX, f32::min);
                    let below = shapes.iter().map(|s| s.rect.at[1] + s.rect.size[1]).fold(f32::MIN, f32::max);
                    let at = [left, below + canvas::TITLE];
                    cx.actions.push(self.make(id, vec![Op::Add { kind: f.kind.clone(), at }]));
                    self.view.fit(true);
                    cx.show_pane("properties");
                }
            }
        }
    }

    fn inventory_nodes(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph, width: f32, matches: &impl Fn(&str) -> bool) {
        use crate::ui::kit::row::Row;

        let ui = cx.ui;
        for (i, title) in words::GROUPS.iter().enumerate() {
            let nodes: Vec<_> = graph.nodes.iter().filter(|n| words::group(&n.kind) == i && (matches(n.title()) || matches(n.kind.label()))).collect();
            if nodes.is_empty() {
                continue;
            }
            let key = format!("graph-inventory-group-{i}");
            let open = &mut self.inventory_groups[i];
            let count = nodes.len().to_string();
            let hit = Row::new(&key, title).tree(0, Some(*open)).note(&count).does("Folds and opens these nodes").show_width(ui, width);
            *open = hit.fold.unwrap_or(if hit.clicked { !*open } else { *open });
            if !*open {
                continue;
            }
            for n in nodes {
                let id = format!("graph-node-{}", n.id.0);
                if Row::new(&id, n.title()).icon(words::icon(&n.kind)).tree(1, None)
                    .selected(self.view.picked.contains(&n.id.0), cx.focused)
                    .does("Frame this node, expand its outputs and show its values").show_width(ui, width).clicked {
                    self.go(n.id);
                    cx.show_pane("properties");
                }
            }
        }
    }

    fn inventory_pictures(
        &mut self,
        ui: &Ui,
        graph: &Graph,
        pictures: &std::collections::BTreeMap<NodeId, TextureId>,
        column: &mut Column<'_>,
        matches: &impl Fn(&str) -> bool,
    ) {
        use crate::ui::kit::{card::Card, form};

        let used = words::read(graph);
        let mut shown = std::collections::BTreeSet::new();
        let pictures_in_use: Vec<_> = graph.nodes.iter().filter(|n| !n.off && used.contains(&n.id))
            .filter_map(|n| Some((n, n.kind.picture().filter(|p| !p.is_empty())?)))
            .filter(|(n, path)| (matches(n.title()) || matches(path)) && shown.insert(*path))
            .collect();
        if pictures_in_use.is_empty() {
            return;
        }
        column.put(|_| form::band(ui, "graph-pictures-in-use", "Pictures in use", &pictures_in_use.len().to_string(), &mut self.pictures_open));
        if self.pictures_open {
            column.inset(Pad::all(space::EDGE), |column| {
                let [wide, photo] = size::MATERIAL_PICTURE;
                let across = layout::tile_columns(column.width(), wide, space::EDGE, pictures_in_use.len());
                let parts = vec![Len::Is(wide.min(column.width())); across];
                column.gap(space::EDGE);
                for row in pictures_in_use.chunks(across) {
                    column.beside(&parts[..row.len()], space::EDGE, |i, cell| cell.put(|width| {
                        let (n, path) = row[i];
                        let id = format!("graph-picture-{}", n.id.0);
                        let tip = Tip::new(n.title(), path).note(words::leaf(path));
                        let card = Card { id: &id, tip, note: "", icon: Icon::Picture, picture: pictures.get(&n.id).copied(), selected: self.view.picked.contains(&n.id.0), off: None };
                        if card.named_swatch(ui, [width, photo]).clicked {
                            self.go(n.id);
                        }
                    }));
                }
            });
        }
    }

    /// Pick `node` alone and bring it into sight.
    pub(super) fn go(&mut self, node: NodeId) {
        self.view.pick([node.0]);
        self.view.fit(true);
    }

    /// Edits that make nodes, which are picked once they are in.
    pub(super) fn make(&mut self, id: u64, ops: Vec<Op>) -> Action {
        self.coming = Some(self.graph.next_id().0);
        edit(id, ops)
    }

    /// An edit of a drag: one undo step until `done`.
    pub(super) fn dragged(&mut self, id: u64, ops: Vec<Op>, done: bool) -> Action {
        let run = Some(self.run);
        self.run += u64::from(done);
        Action::Material(MaterialAction::Graph { graph: id, ops, run })
    }

    /// An edit of a field that is typed in or dragged: one undo step until it
    /// is left ([`Sheet::settle`]).
    pub(super) fn typed(&mut self, id: u64, ops: Vec<Op>) -> Action {
        self.typing = true;
        self.dragged(id, ops, false)
    }

    /// Ends the step of a field nobody is in any more.
    pub(super) fn settle(&mut self, ui: &Ui) {
        if self.typing && !ui.is_any_item_active() {
            self.typing = false;
            self.run += 1;
        }
    }

    /// The graph in its canvas area, with the current clipboard and node pictures.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area, clip: &mut Option<Clip>, above: bool, picture: &dyn Fn(NodeId) -> Option<TextureId>) {
        let ui = cx.ui;
        let hits = self.canvas(ui, area.size(), picture);
        self.drop_picture(cx, id, area);
        for hit in hits {
            self.answer(cx, id, hit, clip);
        }
        self.facts(ui, area, above);
        self.banner(ui, area);
        self.call(cx, id, area);
        area.draw(ui, |area| {
            // Asked for from the bar, a node goes in the middle of what is seen.
            if std::mem::take(&mut self.wants_add) {
                let at = self.view.sheet(area.size().map(|s| s * 0.5));
                self.ask(ui, at, None);
            }
            self.menus(cx, id, clip);
        });
    }

    fn drop_picture(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let (corner, end) = area.corners();
        let dropped = drag::land(ui, corner, end, |c| match &c.what {
            drag::Cargo::Tag { class, .. } if class == "bitm" => {
                let kind = Kind::Texture { picture: String::new(), repeat: true };
                Some(words::full(&self.graph, &kind).map_or(Ok("Add it as a picture".to_owned()), |why| Err(why.to_owned())))
            }
            _ => None,
        });
        if let Some(drag::Carried { what: drag::Cargo::Tag { path, .. }, .. }) = dropped {
            let pointer = ui.io().mouse_pos();
            let at = self.view.sheet([pointer[0] - corner[0], pointer[1] - corner[1]]);
            let kind = Kind::Texture { picture: path, repeat: true };
            let action = self.make(id, vec![Op::Add { kind, at }]);
            cx.actions.push(action);
        }
    }

    fn canvas(&mut self, ui: &Ui, size: [f32; 2], picture: &dyn Fn(NodeId) -> Option<TextureId>) -> Vec<Hit> {
        let graph = self.graph.clone();
        let said: Vec<Said> = graph
            .nodes
            .iter()
            .map(|n| Said {
                does: n.kind.about().to_owned(),
                takes: n
                    .kind
                    .inputs()
                    .iter()
                    .map(|p| {
                        let now = match (graph.source(n.id, p.id), p.unwired) {
                            (Some(end), _) => words::from(&graph, end),
                            (None, Unwired::ModelUv) => "Where the model puts it".to_owned(),
                            (None, Unwired::ModelNormal) => "The model's own".to_owned(),
                            (None, Unwired::Value(_)) => n.value(p.id).map(words::value).unwrap_or_default(),
                        };
                        (format!("Takes {}. {now}", p.ty.label()), now)
                    })
                    .collect(),
                gives: n.kind.outputs().iter().map(|o| format!("Gives {}", o.ty.label())).collect(),
                wrong: self.wrong.iter().find(|w| w.node == Some(n.id) && (w.error || w.missing_picture.is_some() || w.fix == Some(Fix::Picture))).map(|w| w.short.clone()),
            })
            .collect();
        let nodes: Vec<Node<'_>> = graph
            .nodes
            .iter()
            .zip(&said)
            .map(|(n, said)| {
                let takes = n.kind.inputs().iter().zip(&said.takes).map(|(p, (does, now))| Dot {
                    name: if matches!(n.kind, Kind::Pulse { .. }) && p.id == "speed" { "Rate" } else { p.label },
                    does,
                    colour: words::ink(p.ty),
                    joined: graph.source(n.id, p.id).is_some(),
                    now: match n.value(p.id).filter(|_| graph.source(n.id, p.id).is_none()) {
                        Some(Value::Number(value)) => Now::Number { value, step: 0.01 },
                        Some(Value::Colour(c)) => Now::Colour(c),
                        Some(Value::Uv(_)) => Now::Words(now),
                        None => Now::Nothing,
                    },
                });
                // Preserve the port index of every live wire. Picking the node reveals
                // all remaining channels for starting a new connection.
                let visible = if matches!(n.kind, Kind::Texture { .. }) && !self.view.picked.contains(&n.id.0) {
                    n.kind.outputs().iter().rposition(|o| graph.wires.iter().any(|w| w.from.node == n.id && w.from.port == o.id))
                        .map_or(1, |i| i + 1)
                } else { n.kind.outputs().len() };
                let gives = n.kind.outputs().iter().zip(&said.gives).take(visible).map(|(o, does)| Dot {
                    name: o.label,
                    does,
                    colour: words::ink(o.ty),
                    joined: graph.wires.iter().any(|w| w.from.node == n.id && w.from.port == o.id),
                    now: Now::Nothing,
                });
                Node {
                    id: n.id.0,
                    at: n.at,
                    icon: words::icon(&n.kind),
                    name: n.title(),
                    does: &said.does,
                    picture: n.kind.picture().map(|_| picture(n.id)),
                    screen: false,
                    middle: false,
                    takes: takes.collect(),
                    gives: gives.collect(),
                    wrong: said.wrong.as_deref(),
                    off: n.off,
                }
            })
            .collect();
        let wires: Vec<Wire<'_>> = graph
            .wires
            .iter()
            .filter_map(|w| Some(Wire { from: row_of(&graph, &w.from, true)?, to: row_of(&graph, &w.to, false)?, bends: &w.bends, broken: false, words: "" }))
            .collect();
        let framed: Vec<Vec<u32>> = graph.groups.iter().map(|g| g.nodes.iter().map(|n| n.0).collect()).collect();
        let groups: Vec<Group<'_>> = graph.groups.iter().zip(&framed).map(|(g, nodes)| Group { name: &g.name, note: "", nodes }).collect();
        let joins = |from: End, to: End| match (end_of(&graph, from), end_of(&graph, to)) {
            (Some(from), Some(to)) => graph.cannot_join(&from, &to).map_or(Ok(()), Err),
            _ => Err("That dot is gone".to_owned()),
        };
        Canvas { id: "material", nodes: &nodes, wires: &wires, groups: &groups, joins: &joins, off: None }.show(ui, size, &mut self.view)
    }

    /// Does what the canvas was asked.
    fn answer(&mut self, cx: &mut Cx<'_, '_>, id: u64, hit: Hit, clip: &mut Option<Clip>) {
        let graph = self.graph.clone();
        let ui = cx.ui;
        match hit {
            Hit::Picked => {}
            Hit::Moved { places, done } => {
                let places = places.into_iter().map(|(n, at)| Placed { node: NodeId(n), at }).collect();
                let action = self.dragged(id, vec![Op::Arrange { places }], done);
                cx.actions.push(action);
            }
            Hit::Join { from, to, was } => {
                let (Some(from), Some(to)) = (end_of(&graph, from), end_of(&graph, to)) else { return };
                let was = was.and_then(|w| end_of(&graph, w)).filter(|w| *w != to).map(|to| Op::Disconnect { to });
                cx.actions.push(edit(id, was.into_iter().chain([Op::Connect { from, to }]).collect()));
            }
            Hit::Cut(to) => {
                if let Some(to) = end_of(&graph, to) {
                    cx.actions.push(edit(id, vec![Op::Disconnect { to }]));
                }
            }
            Hit::Loose { end, at } => self.ask(ui, at, Some(end)),
            Hit::Add(_) => {
                self.focus_find = true;
                cx.show_pane("nodes");
            }
            Hit::Into { node, to } => {
                if let Some(ops) = end_of(&graph, to).and_then(|to| graph.put_into(NodeId(node), &to)) {
                    cx.actions.push(edit(id, ops));
                }
            }
            Hit::Bend { to, bends, done } => {
                if let Some(to) = end_of(&graph, to) {
                    let action = self.dragged(id, vec![Op::Bend { to, bends }], done);
                    cx.actions.push(action);
                }
            }
            Hit::Number { end, value, done } => {
                if let Some(end) = end_of(&graph, end) {
                    let op = Op::Value { node: end.node, input: end.port, value: Value::Number(value) };
                    let action = self.dragged(id, vec![op], done);
                    cx.actions.push(action);
                }
            }
            Hit::Value(end) => {
                self.view.pick([end.node]);
                cx.show_pane("properties");
            }
            Hit::Name { node, name } => cx.actions.push(edit(id, vec![Op::Name { node: NodeId(node), name }])),
            Hit::GroupName(i, name) => {
                // An empty name would take the group apart.
                if let Some(g) = graph.groups.get(i).filter(|_| !name.trim().is_empty()) {
                    cx.actions.push(edit(id, vec![Op::Group { nodes: g.nodes.clone(), name }]));
                }
            }
            Hit::Picture(node) => {
                let path = graph.node(NodeId(node)).and_then(|n| n.kind.picture()).filter(|p| !p.is_empty());
                match path {
                    Some(path) => super::open_tag(cx.app, words::BITM, path, cx.actions),
                    None => {
                        self.view.pick([node]);
                        cx.show_pane("properties");
                    }
                }
            }
            Hit::Menu { on, at, anchor } => {
                self.menu = Some((on, at));
                menu::open_at(ui, MENU, anchor);
            }
            Hit::Delete => self.delete(id, cx.actions),
            Hit::Duplicate => self.duplicate(cx.app, id, cx.actions),
            Hit::Copy => *clip = self.copy(cx.app, id).or(clip.take()),
            Hit::Paste(at) => self.paste(id, clip.as_ref(), at, cx.actions),
            Hit::Step(_) | Hit::Fold(_) => {}
        }
    }

    fn ask(&mut self, ui: &Ui, at: [f32; 2], end: Option<End>) {
        self.adding = Some(Adding { at, end });
        self.typed.clear();
        menu::open_here(ui, ADD);
    }

    pub(super) fn delete(&self, id: u64, actions: &mut Vec<Action>) {
        let nodes = self.loose();
        if !nodes.is_empty() {
            actions.push(edit(id, vec![Op::Remove { nodes }]));
        }
    }

    fn copy(&self, app: &App, id: u64) -> Option<Clip> {
        let nodes = self.loose();
        (!nodes.is_empty()).then(|| app.shader_graphs.get(id).ok().map(|open| open.doc.copy(&nodes)))?
    }

    pub(super) fn duplicate(&mut self, app: &App, id: u64, actions: &mut Vec<Action>) {
        if let Some(clip) = self.copy(app, id) {
            let action = self.make(id, vec![Op::Paste { clip, by: [canvas::TITLE; 2] }]);
            actions.push(action);
        }
    }

    fn paste(&mut self, id: u64, clip: Option<&Clip>, at: [f32; 2], actions: &mut Vec<Action>) {
        let Some(clip) = clip.filter(|c| !c.nodes.is_empty()) else { return };
        let least = |i: usize| clip.nodes.iter().map(|n| n.at[i]).fold(f32::MAX, f32::min);
        let by = [0, 1].map(|i| ((at[i] - least(i)) / 8.0).round() * 8.0);
        let action = self.make(id, vec![Op::Paste { clip: clip.clone(), by }]);
        actions.push(action);
    }

    pub(super) fn group(&mut self, id: u64, actions: &mut Vec<Action>) {
        let nodes = self.picked();
        if let Some(first) = nodes.first() {
            self.naming = Some(*first);
            actions.push(edit(id, vec![Op::Group { nodes, name: "Group".to_owned() }]));
        }
    }

    /// How much there is of what, on glass at the sheet's foot.
    /// Counts from the open graph, at the edge matching the preview layout.
    fn facts(&self, ui: &Ui, area: Area, above: bool) {
        let nodes = crate::app::frame::plural(self.graph.nodes.len(), "node", "nodes");
        let (other, ink) = if above {
            (crate::app::frame::plural(self.graph.wires.len(), "wire", "wires"), t::TEXT)
        } else {
            (format!("{} of {} pictures", self.cost.as_ref().map_or(0, |c| c.pictures), sg::MAX_TEXTURES), t::DIM)
        };
        let zoom = format!("{:.0}%", self.view.zoom() * 100.0);
        let parts = [(nodes.as_str(), t::TEXT), (other.as_str(), ink), (zoom.as_str(), ink)];
        let edge = if above { Stick::BottomRight } else { Stick::BottomLeft };
        super::glass_note(ui, area, edge, "material-facts", None, &parts);
    }

    /// A tag missing here may still be in another level. Only widen
    /// the wording once the disc index covers the level we are editing.
    pub(super) fn locate_missing(&mut self, app: &mut App) {
        if !self.wrong.iter().any(|w| w.missing_picture.is_some()) {
            return;
        }
        let _ = app.index();
        for wrong in &mut self.wrong {
            let Some(path) = wrong.missing_picture.as_deref() else { continue };
            let Some(node) = wrong.node.and_then(|id| self.graph.node(id)) else { continue };
            let where_ = Self::missing_where(app, path);
            wrong.why = format!("{} has a picture that is not in {where_}", node.title());
        }
    }

    fn missing_where(app: &App, path: &str) -> &'static str {
        if let Some(ix) = app.index_now()
            && ix.problems.is_empty()
            && app.session.map_name().is_some_and(|map| ix.maps.contains_key(map))
            && !ix.has_tag(&::tags::repo::TagKey::new(words::BITM, path))
        {
            "any level"
        } else {
            "this level"
        }
    }

    pub(super) fn picture_problem_status(&self, app: &App) -> Option<String> {
        let wrong = self.wrong.iter().find(|w| w.error && w.missing_picture.is_some())?;
        let path = wrong.missing_picture.as_deref()?;
        let where_ = Self::missing_where(app, path);
        let mut status = format!("{} is not in {where_}.", words::leaf(path));
        if let Some(Fix::Edit(label, _)) = &wrong.fix
            && let Some(suggestion) = label.strip_prefix("Use ")
        {
            status.push_str(&format!(" The nearest name is {suggestion}."));
        }
        Some(status)
    }

    /// That the preview is not of the graph as it is.
    fn banner(&self, ui: &Ui, area: Area) {
        if self.built.last_good().is_some() {
            let words = [("The preview shows the last one that worked", t::TEXT)];
            super::glass_note(ui, area, Stick::TopLeft, "material-old", Some(Level::Error), &words);
        } else if self.alone.is_some() {
            let words = [("The preview shows one node alone", t::TEXT), ("Right click for the whole", t::DIM)];
            super::glass_note(ui, area, Stick::TopLeft, "material-alone", Some(Level::Info), &words);
        }
    }

    /// Beside the one node that is picked, what puts it right.
    fn call(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let picked = self.picked();
        let &[picked] = picked.as_slice() else { return };
        let Some(wrong) = self.wrong.iter().find(|w| w.node == Some(picked) && w.missing_picture.is_some()) else { return };
        let Some(path) = wrong.missing_picture.as_deref() else { return };
        let Some(n) = self.graph.node(picked) else { return };

        let pad = Pad::all(space::EDGE);
        let safe = area.pad(pad);
        let width = size::MATERIAL_REPAIR.min(safe.width());
        let inner = safe.stick(Stick::TopLeft, [width, safe.height()]).pad(pad).width();
        if inner < 1.0 {
            return;
        }
        let path = path.replace('\\', " / ");
        let lines = say::wrap_lines(ui, &path, inner);
        let pick = Button::new("material-call-pick", "Pick…", "Shows every picture of the level")
            .tone(if matches!(wrong.fix, Some(Fix::Picture)) { Tone::Primary } else { Tone::Plain });
        let fix = if let Some(Fix::Edit(words, ops)) = &wrong.fix {
            Some((Button::new("material-call-fix", words, "Puts the nearest one there is in its place").tone(Tone::Primary), ops))
        } else {
            None
        };
        let buttons: Vec<_> = fix.iter().map(|(button, _)| *button).chain([pick]).collect();
        let sizes: Vec<_> = buttons.iter().map(|button| [button.natural(ui).min(inner), size::button()]).collect();
        let gaps = [space::WORD, space::GROUP];
        let high = pad.top + size::MESSAGE_ROW + lines.len() as f32 * ui.text_line_height()
            + space::WORD + layout::flow_height(inner, gaps, &sizes) + pad.bottom;
        if high > safe.height() {
            return;
        }

        // Anchor to the selected node in graph space. Keep the whole
        // card inside the canvas when the node reaches an edge.
        let (origin, _) = area.corners();
        let (min, max) = safe.corners();
        let left = self.view.point([n.at[0], n.at[1] + canvas::PICTURE + space::EDGE]);
        let right = self.view.point([n.at[0] + canvas::WIDTH, n.at[1]])[0] + space::EDGE + space::ICON;
        if right <= 0.0 || left[0] >= area.width() || left[1] < 0.0 || left[1] >= area.height() {
            return;
        }
        let right = origin[0] + right;
        let x = if right + width <= max[0] { right } else { origin[0] + left[0] - space::EDGE - width };
        let card = safe.pad(Pad {
            left: (x - min[0]).clamp(0.0, safe.width() - width),
            top: (origin[1] + left[1] - min[1]).clamp(0.0, safe.height() - high),
            ..Pad::default()
        }).stick(Stick::TopLeft, [width, high]);
        let mut pick_picture = false;
        card.overlay_controls(ui, "##material-call", |card| {
            bar::glass(ui, card.size());
            layout::column_wide(ui, card.width(), |column| {
                column.inset(pad, |column| {
                    column.put(|width| {
                        let _bold = say::push_bold(ui);
                        feedback::message(ui, if wrong.error { Level::Error } else { Level::Warning }, &wrong.short, width);
                    });
                    column.put(|_| {
                        for line in &lines {
                            say::muted(ui, line);
                        }
                    });
                    column.space(space::WORD);
                    column.put(|width| {
                        layout::flow(ui, width, gaps, &sizes, |i, cell| {
                            if buttons[i].width(cell.width()).show(ui) {
                                if let Some((_, ops)) = fix.filter(|_| i == 0) {
                                    cx.actions.push(edit(id, ops.clone()));
                                } else {
                                    pick_picture = true;
                                }
                            }
                        });
                    });
                });
            });
        });
        if pick_picture {
            self.pick_picture = Some(picked);
            cx.show_pane("properties");
        }
    }

    fn menus(&mut self, cx: &mut Cx<'_, '_>, id: u64, clip: &mut Option<Clip>) {
        let ui = cx.ui;
        if let Some(_menu) = menu::popup(ui, MENU)
            && let Some((on, at)) = self.menu
        {
            match on {
                On::Node(node) => self.node_menu(cx, id, NodeId(node), clip),
                On::Wire(to) => {
                    if MenuRow::new("wire-cut", "Take the line away").icon(Icon::Delete).key(Bound::Own("Delete")).show(ui)
                        && let Some(to) = end_of(&self.graph, to)
                    {
                        cx.actions.push(edit(id, vec![Op::Disconnect { to }]));
                    }
                }
                On::Sheet => self.sheet_menu(cx, id, at, clip),
            }
        }
        if let Some(_list) = menu::here(ui, ADD)
            && let Some(adding) = self.adding
            && let Some(ops) = self.add_list(ui, adding)
        {
            let action = self.make(id, ops);
            cx.actions.push(action);
        }
    }

    fn sheet_menu(&mut self, cx: &mut Cx<'_, '_>, id: u64, at: [f32; 2], clip: &Option<Clip>) {
        let ui = cx.ui;
        let mut picked = None;
        menu::sub(ui, "material-add-here", "Add a node", "A node here", None, || picked = kinds(ui, "add", &self.graph));
        if let Some(kind) = picked {
            let action = self.make(id, vec![Op::Add { kind, at }]);
            cx.actions.push(action);
        }
        let none = clip.is_none().then_some("Nothing was copied");
        if MenuRow::new("sheet-paste", "Paste").icon(Icon::Paste).key(Bound::Own("Cmd+V")).off(none).show(ui) {
            self.paste(id, clip.as_ref(), at, cx.actions);
        }
        menu::rule(ui);
        if MenuRow::new("sheet-fit", "Fit the whole graph").icon(Icon::Fit).show(ui) {
            self.view.fit(false);
        }
        if MenuRow::new("sheet-sort", "Sort into columns").icon(Icon::Sort).show(ui) {
            cx.actions.push(edit(id, vec![self.graph.tidy(&[])]));
        }
        if self.alone.is_some() && MenuRow::new("sheet-whole", "Show the whole material").icon(Icon::Show).show(ui) {
            self.alone = None;
        }
    }

    fn node_menu(&mut self, cx: &mut Cx<'_, '_>, id: u64, node: NodeId, clip: &mut Option<Clip>) {
        let ui = cx.ui;
        let graph = self.graph.clone();
        let Some(n) = graph.node(node) else { return };
        let nodes = self.loose();
        let surface = nodes.is_empty().then_some("A material has one surface, always");
        if MenuRow::new("node-duplicate", "Duplicate").icon(Icon::Duplicate).key(Bound::Own("Cmd+D")).off(surface).show(ui) {
            self.duplicate(cx.app, id, cx.actions);
        }
        if MenuRow::new("node-copy", "Copy").icon(Icon::Copy).key(Bound::Own("Cmd+C")).off(surface).show(ui) {
            *clip = self.copy(cx.app, id).or(clip.take());
        }
        if MenuRow::new("node-name", "Rename").icon(Icon::Label).does("Changes the name shown on the node").key(Bound::Own("F2")).show(ui) {
            self.view.name(node.0, n.title());
        }
        menu::rule(ui);
        let out = n.kind.outputs().iter().find(|o| o.ty != Type::Uv);
        let shown = self.alone.as_ref().is_some_and(|end| end.node == node);
        let none = out.is_none().then_some("It gives nothing that can be seen on its own");
        if MenuRow::new("node-alone", "Show only this").does("Puts this node's result on the model").icon(Icon::Show).check(shown).off(none).show(ui) {
            self.alone = out.filter(|_| !shown).map(|o| sg::End::new(node, o.id));
        }
        let off = !n.off;
        let does = "What it is given goes past it unchanged";
        if MenuRow::new("node-off", "Turned off").does(does).check(n.off).off(surface).show(ui) {
            cx.actions.push(edit(id, vec![Op::Off { nodes: nodes.clone(), off }]));
        }
        let mut other = None;
        menu::sub(ui, "node-replace", "Replace with", "Another kind in its place, with the lines that fit it", surface, || other = kinds(ui, "replace", &graph));
        if let Some(kind) = other {
            cx.actions.push(edit(id, vec![Op::Replace { node, kind }]));
        }
        menu::rule(ui);
        if MenuRow::new("node-group", "Group").does("Frames what is picked together, under a name").icon(Icon::Group).show(ui) {
            self.group(id, cx.actions);
        }
        let framed = graph.groups.iter().any(|g| g.nodes.contains(&node));
        if framed && MenuRow::new("node-ungroup", "Take it out of its group").show(ui) {
            cx.actions.push(edit(id, vec![Op::Group { nodes: self.picked(), name: String::new() }]));
        }
        menu::rule(ui);
        if MenuRow::new("node-out", "Delete and join up").does("Takes it out and joins what fed it to what it gave").off(surface).show(ui) {
            cx.actions.push(edit(id, vec![Op::TakeOut { nodes }]));
        }
        if MenuRow::new("node-delete", "Delete").icon(Icon::Delete).key(Bound::Own("Delete")).danger().off(surface).show(ui) {
            self.delete(id, cx.actions);
        }
    }

    /// The list of nodes: those the loose wire can go to, by what they are
    /// for, or by the words typed. The edits that add the one picked.
    fn add_list(&mut self, ui: &Ui, adding: Adding) -> Option<Vec<Op>> {
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        layout::column_wide(ui, size::NODE_PICKER, |column| {
            column.put(|width| search(ui, "material-find", Tip::new("Find a node", "Shows only the nodes with these words"), "Find a node", &mut self.typed, width));
        });
        let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let end = adding.end.and_then(|e| Some((e.gives, end_of(&self.graph, e)?)));
        let loose = end.as_ref().and_then(|(gives, end)| {
            let kind = &self.graph.node(end.node)?.kind;
            Some(if *gives { Loose::Gives(kind.output(&end.port)?.ty) } else { Loose::Takes(kind.input(&end.port)?.ty) })
        });
        let found = sg::find(&self.typed, loose);
        let mut picked = None;
        let row = |f: &sg::Found| MenuRow::new(&format!("add-{}", f.label), f.label).does(f.about).icon(words::icon(&f.kind)).off(words::full(&self.graph, &f.kind)).show(ui);
        Area::here(ui, [size::NODE_PICKER, ADD_ROWS as f32 * size::dialog_row()]).scroll(ui, "##material-kinds", |column| column.put(|_| {
            if found.is_empty() {
                menu::group(ui, "No node by that name");
            } else if self.typed.trim().is_empty() {
                for (g, title) in words::GROUPS.iter().enumerate() {
                    let mut here = found.iter().filter(|f| words::group(&f.kind) == g).peekable();
                    if here.peek().is_none() {
                        continue;
                    }
                    menu::group(ui, title);
                    for f in here {
                        if row(f) {
                            picked = Some(f.clone());
                        }
                    }
                }
            } else {
                for (n, f) in found.iter().enumerate() {
                    if row(f) || (enter && n == 0 && words::full(&self.graph, &f.kind).is_none()) {
                        picked = Some(f.clone());
                    }
                }
            }
        }));
        let found = picked?;
        ui.close_current_popup();
        let node = self.graph.next_id();
        let mut ops = vec![Op::Add { kind: found.kind, at: adding.at }];
        if let (Some((gives, end)), Some(port)) = (end, found.port) {
            let new = sg::End::new(node, port);
            let (from, to) = if gives { (end, new) } else { (new, end) };
            ops.push(Op::Connect { from, to });
        }
        Some(ops)
    }
}

/// Every kind, in a menu for each group. The one picked.
fn kinds(ui: &Ui, id: &str, graph: &Graph) -> Option<Kind> {
    let mut picked = None;
    let all = Kind::all();
    for (g, title) in words::GROUPS.iter().enumerate() {
        menu::sub(ui, &format!("{id}-{g}"), title, "", None, || {
            for kind in all.iter().filter(|k| words::group(k) == g) {
                let own = format!("{id}-{}", kind.label());
                let row = MenuRow::new(&own, kind.label()).does(kind.about()).icon(words::icon(kind));
                if row.off(words::full(graph, kind)).show(ui) {
                    picked = Some(kind.clone());
                }
            }
        });
    }
    picked
}

/// Edits to graph `id`, one undo step.
pub(super) fn edit(id: u64, ops: Vec<Op>) -> Action {
    Action::Material(MaterialAction::Graph { graph: id, ops, run: None })
}

/// The same wave and phase as graph.wgsl. A connected input may depend on
/// the pixel, so do not substitute its stored default.
pub(super) fn pulse(ui: &Ui, width: f32, graph: &Graph, node: &sg::Node, time: f32) -> Option<f32> {
    use crate::ui::kit::{plot::{Plot, Point, Trace}, row::Row, words as say};
    let Kind::Pulse { wave } = &node.kind else { return None };
    let [Some(low), Some(high), Some(speed), Some(offset)] = ["low", "high", "speed", "offset"].map(|port| {
        if graph.source(node.id, port).is_some() { return None; }
        match node.value(port)? { Value::Number(v) => Some(v), _ => None }
    }) else {
        say::wrapped(ui, "A wire drives this pulse. Its value can vary across the surface.");
        return None;
    };
    let value = |t: f32| {
        let phase = (t * speed + offset).rem_euclid(1.0);
        let unit = match wave {
            sg::Wave::Smooth => 0.5 - 0.5 * (std::f32::consts::TAU * phase).cos(),
            sg::Wave::Triangle => 1.0 - (2.0 * phase - 1.0).abs(),
            sg::Wave::Saw => phase,
            sg::Wave::Blink => if phase < 0.5 { 1.0 } else { 0.0 },
        };
        low + (high - low) * unit
    };
    let points: Vec<_> = (0..=96).map(|i| {
        let x = time + (i as f32 - 48.0) / 48.0;
        Point { x, y: value(x), within: None, marked: i == 48 }
    }).collect();
    let chart = Plot {
        id: "pulse-trace", name: "Pulse", does: "Pick a sample to stop both previews at its time",
        points: &points, others: &[], level: None, ends: None, value: &|v| format!("{v:.2}"),
        said: &|i| format!("{:.2} s · {:.3}", points[i].x, points[i].y), feet: ["", ""],
    };
    let trace = Trace::Pulse;
    let area = Area::here(ui, [width, trace.height()]);
    let plot = area.pad(Pad::sides(space::EDGE, 0.0));
    let hit = plot.draw(ui, |slot| chart.show_trace(ui, slot.width(), Some(48), trace))?;
    let elapsed = format!("{time:.2} s");
    let mut readers = graph.wires.iter().filter(|w| w.from.node == node.id);
    let reader = readers.next().filter(|_| readers.next().is_none());
    let label = reader.and_then(|w| graph.node(w.to.node)?.kind.input(&w.to.port)).map_or("Value", |port| port.label);
    let value = format!("{label} {:.2}", value(time));
    area.stick(Stick::Bottom, [width, size::MESSAGE_ROW]).overlay(ui, |slot| {
        Row::new("pulse-reading", &elapsed).icon(Icon::Clock).note(&value).pitch(size::MESSAGE_ROW).show_width(ui, slot.width());
    });
    hit.picked.map(|i| points[i].x)
}

/// The document's end at a dot of the canvas.
fn end_of(graph: &Graph, e: End) -> Option<sg::End> {
    let n = graph.node(NodeId(e.node))?;
    let port = if e.gives { n.kind.outputs().get(e.row)?.id } else { n.kind.inputs().get(e.row)?.id };
    Some(sg::End::new(n.id, port))
}

/// The canvas's dot for an end of the document.
fn row_of(graph: &Graph, end: &sg::End, gives: bool) -> Option<End> {
    let kind = &graph.node(end.node)?.kind;
    let row = if gives { kind.outputs().iter().position(|o| o.id == end.port) } else { kind.inputs().iter().position(|p| p.id == end.port) };
    Some(End { node: end.node.0, row: row?, gives })
}

/// Whether nothing was done to a graph yet, so the starts are offered.
pub(super) fn is_new(doc: &Document, saved: bool, begun: bool) -> bool {
    !begun && !saved && !doc.can_undo() && !doc.can_redo() && words::is_blank(doc.graph())
}

/// The same, of graph `id` with what its sheet was told.
pub(super) fn is_new_of(app: &App, id: u64, sheet: &Sheet) -> bool {
    app.shader_graphs.get(id).is_ok_and(|open| is_new(&open.doc, open.path.is_some(), sheet.begun))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_and_the_documents_end_are_the_same() {
        let graph = sg::Template::Metal.graph();
        for w in &graph.wires {
            for (end, gives) in [(&w.from, true), (&w.to, false)] {
                assert_eq!(end_of(&graph, row_of(&graph, end, gives).unwrap()).as_ref(), Some(end));
            }
        }
        assert_eq!(end_of(&graph, End { node: 0, row: 99, gives: false }), None);
    }

    #[test]
    fn a_graph_that_breaks_keeps_the_last_program_that_worked() {
        let mut built = Built::default();
        let whole = Arc::new(sg::Template::Glass.graph());
        built.build(&whole, None, true, 1.0);
        let worked = built.program.clone().unwrap();
        assert_eq!(built.old, None);
        let mut broken = Graph::clone(&whole);
        broken.nodes.retain(|n| n.kind != Kind::Surface);
        built.build(&Arc::new(broken), None, false, 5.0);
        assert_eq!((built.program.as_ref(), built.old), (Some(&worked), Some(5.0)));
        built.build(&whole, None, true, 9.0);
        assert!(Arc::ptr_eq(built.program.as_ref().unwrap(), &worked), "the same program is the same");
        assert_eq!(built.old, None);
    }

    #[test]
    fn a_graph_that_breaks_before_its_first_frame_keeps_the_previous_program() {
        let mut app = App::new();
        let id = app.shader_graphs.start(Some(sg::Template::Glass), None).unwrap();
        let before = app.shader_graphs.get(id).unwrap().doc.graph().compile().unwrap();
        let edits = vec![Op::Add { kind: Kind::Number, at: [0.0; 2] }; sg::MAX_VALUES];
        app.shader_graphs.edit(id, &edits, None).unwrap();

        let mut sheet = Sheet::new();
        sheet.follow(&app, id, 5.0);
        assert!(sheet.errors() > 0);
        assert_eq!(sheet.built.program.as_deref(), Some(&before));
        assert_eq!(sheet.built.last_good(), Some(5.0));
        assert_eq!(app.shader_graphs.get(id).unwrap().doc.graph(), sheet.graph.as_ref());
    }

    #[test]
    fn a_new_graph_offers_its_starts_until_something_is_done() {
        let mut doc = Document::open(Graph::new("New")).unwrap();
        assert!(is_new(&doc, false, false) && !is_new(&doc, true, false) && !is_new(&doc, false, true));
        doc.apply(&Op::Start { template: Some(sg::Template::Water) }).unwrap();
        assert!(!is_new(&doc, false, false));
        doc.undo();
        assert!(!is_new(&doc, false, false), "a step can be done again");
    }
}
