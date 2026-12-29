//! A material (docs/apps/studio/design/material.md): one of our own as
//! nodes on a sheet ([`sheet`]) or their values as a form ([`node`]), or
//! one of the disc's as a form ([`form`]) or as nodes to read ([`disc`]).
//! Beside it the preview, what is picked, what is wrong and the code.

pub(in crate::ui) mod disc;
mod form;
mod node;
mod preview;
mod problems;
mod sheet;
mod start;
mod words;

use std::collections::BTreeMap;

use dear_imgui_rs::Ui;
use map::TagId;
use shader_edit::graph::{Clip, Op, Template};

use self::disc::Disc;
use self::preview::Preview;
use self::sheet::Sheet;
use super::parts::{glass_width, on_glass, open_tag};
use super::tag;
use crate::app::frame;
use crate::app::material::MaterialAction;
use crate::app::shader::SHAD;
use crate::app::shell::Page;
use crate::app::{Action, App, Doc};
use crate::fields;
use crate::fields::shader::CodeUi;
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::still;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};


/// What is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Front {
    /// A graph of our own, by its number.
    Graph(u64),
    /// A material of the disc.
    Disc(TagId),
    /// A material this level has not got.
    Missing,
}

fn front(app: &App, page: Page) -> Option<Front> {
    match page {
        Page::Doc(Doc::Material(id)) => return app.shader_graphs.get(id).is_ok().then_some(Front::Graph(id)),
        Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky => return None,
        _ => {}
    }
    let (link, key) = tag::front(app)?;
    let its_own = key.group == SHAD && frame::tab_of(&link.address, &link.lens) == "shader";
    its_own.then(|| tag::entry(app).map_or(Front::Missing, |t| Front::Disc(t.id)))
}

/// A part of the old panels in a pane, with the room round it they expect.
fn inset(cx: &mut Cx<'_, '_>, id: &str, draw: impl FnOnce(&mut Cx<'_, '_>)) {
    let ui = cx.ui;
    let room = cx.room;
    let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    crate::ui::kit::pane::window::inset(ui, &format!("##material-{id}"), room, || draw(cx));
}

pub(in crate::ui) struct Material {
    sheets: BTreeMap<u64, Sheet>,
    /// What was copied last, from any of them.
    clip: Option<Clip>,
    preview: Preview,
    ball: Preview,
    side: node::Side,
    beside: tag::side::Panes,
    disc: Disc,
    form: form::Form,
    code: CodeUi,
    /// A graph shows as a form, and a disc material as nodes.
    graph_as_form: bool,
    preview_above_graph: bool,
    disc_as_nodes: bool,
    /// The curve that is open has its pane, and it was brought in front.
    curve: bool,
    curve_shown: bool,
    /// The node last picked moves, so the preview plays.
    moving: bool,
    hint: Option<String>,
    ready: Option<(usize, Front)>,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            sheets: BTreeMap::new(),
            clip: None,
            preview: Preview::new(),
            ball: Preview::new(),
            side: node::Side::default(),
            beside: tag::side::Panes::default(),
            disc: Disc::default(),
            form: form::Form::default(),
            code: CodeUi::default(),
            graph_as_form: false,
            preview_above_graph: false,
            disc_as_nodes: false,
            curve: false,
            curve_shown: false,
            moving: false,
            hint: None,
            ready: None,
        }
    }
}

impl Material {
    /// What is in front, made ready once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Option<Front> {
        let at = front(cx.app, cx.page)?;
        let frame = cx.ui.frame_count();
        if self.ready == Some((frame, at)) {
            return Some(at);
        }
        let other = self.ready.is_none_or(|(_, was)| was != at);
        self.ready = Some((frame, at));
        self.preview.follow(cx.app);
        let open: Vec<u64> = cx.app.shader_graphs.all().iter().map(|g| g.id).collect();
        self.sheets.retain(|id, _| open.contains(id));
        if other {
            self.preview.playing = false;
        }
        match at {
            Front::Graph(id) => {
                let source = cx.app.shader_graphs.get(id).ok().and_then(|g| g.source.as_ref())
                    .filter(|(map, _)| *map == cx.app.art_map()).map(|(_, tag)| *tag);
                if let Some(tag) = source {
                    self.disc.open(cx.app, tag);
                    self.preview.settle(cx.app, &mut self.disc, tag);
                } else {
                    self.preview.settle_ours();
                }
                if cx.app.shader_graphs.compare.as_ref().is_some_and(|(graph, _, _)| *graph == id)
                    && let Some((_, map, tag)) = cx.app.shader_graphs.compare.take()
                    && map == cx.app.art_map()
                {
                    self.preview.stand_on(scenario_edit::native_view::preview::Shape::Object(tag));
                }
                if self.preview.playing { self.preview.seconds += cx.ui.io().delta_time(); }
                let sheet = self.sheets.entry(id).or_insert_with(Sheet::new);
                sheet.begun |= source.is_some();
                sheet.settle(cx.ui);
                sheet.follow(cx.app, id, cx.ui.time());
                sheet.locate_missing(cx.app);
                if let Some(node) = sheet.reveal_limit.take() {
                    sheet.go(node);
                    cx.show_pane("problems");
                }
                if let Some(above) = cx.app.shader_graphs.take_above(id) {
                    self.preview_above_graph = above;
                    if above {
                        cx.show_pane("nodes");
                        cx.show_pane("graph");
                    }
                }
                if let Some((node, problems)) = cx.app.shader_graphs.take_pick(id) {
                    sheet.view.pick([node.0]);
                    sheet.view.fit(false);
                    cx.show_pane("properties");
                    if problems {
                        cx.show_pane("problems");
                    }
                }
                let picked = sheet.picked();
                let moving = picked.iter().any(|n| sheet.graph.node(*n).is_some_and(|n| words::moves(&n.kind)));
                // It is seen to move as soon as it is picked.
                if moving && !self.moving {
                    self.preview.playing = true;
                }
                self.moving = moving;
            }
            Front::Disc(tag) => {
                let entry = cx.app.shown_tags().tag(tag).cloned();
                if let Some(entry) = entry {
                    let st = &mut cx.studio.tags;
                    st.begin(cx.app, &entry);
                    self.beside.sync(cx, &entry);
                }
                if other && self.curve {
                    cx.studio.tags.panel.close_curve();
                }
                self.form.settle(cx.ui);
                self.disc.open(cx.app, tag);
                self.preview.settle(cx.app, &mut self.disc, tag);
                self.disc.follow(cx.app, tag, self.preview.on);
            }
            Front::Missing => {}
        }
        Some(at)
    }

    fn sheet(&self, app: &App) -> Option<&Sheet> {
        match front(app, app.front_page())? {
            Front::Graph(id) => self.sheets.get(&id),
            _ => None,
        }
    }

    /// The bar over a graph of our own.
    fn graph_tools(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let Some(sheet) = self.sheets.get_mut(&id) else { return };
        let ui = cx.ui;
        let form = self.graph_as_form;
        let above = self.preview_above_graph;
        let away = form.then_some("Show the graph first");
        const VIEWS: [(&str, &str); 2] = [("Graph", "The material as nodes joined by lines"), ("Form", "Every node's values, one under another")];
        let preview_tools = bar::gap_width() + size::TOOL + if above { preview::INLINE_TOOLS + 2.0 * bar::next_width() } else { 0.0 };
        bar::tools(ui, "material-tools-more", cx.room[0], tabs::switch_width(ui, &VIEWS) + preview_tools, |end, _| match end {
            bar::End::Left => {
                sheet.add_tool(ui, away);
                bar::gap(ui);
                sheet.duplicate_delete_tools(cx, id, away);
                bar::next(ui);
                sheet.group_tool(cx, id, away);
                bar::gap(ui);
                if Tool::new("material-fit", Icon::Fit, "Fit", "Shows what is picked, or everything").key(Bound::Own("F")).off(away).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    sheet.view.fit(true);
                }
                bar::next(ui);
                sheet.sort_tool(cx, id, away);
                if !sheet::is_new_of(cx.app, id, sheet) {
                    bar::gap(ui);
                    bar::said(ui, "Starts from");
                    bar::next(ui);
                    let mut names: Vec<&str> = Template::ALL.iter().map(|t| t.label()).collect();
                    names.push("Empty");
                    let tip = Tip::new("Start over from", "Puts one of the starts in its place. Undo brings this one back");
                    let width = if above { size::FORM_INLINE_MIN } else { size::MATERIAL_SCOPE };
                    let start = sheet.graph.template;
                    let on = Template::ALL.iter().position(|t| Some(*t) == start).unwrap_or(Template::ALL.len());
                    let label = if start.is_none() && !sheet.graph.wires.is_empty() { "Custom" } else { names[on] };
                    if let Some(n) = Combo::new("material-from", tip, label, width).bar().choose(ui, &names, on) {
                        cx.actions.push(sheet::edit(id, vec![Op::Start { template: Template::ALL.get(n).copied() }]));
                        sheet.view.fit(false);
                    }
                }
            }
            bar::End::Right => {
                if above {
                    self.preview.light_tool(ui, preview::LIGHT_W, true);
                    bar::next(ui);
                    self.preview.play_tool(ui);
                    bar::next(ui);
                }
                let tip = "Show the preview above the graph or in the pane beside it";
                if Tool::new("material-preview-place", Icon::Group, "Preview above graph", tip).switch(self.preview_above_graph).show(ui) {
                    self.preview_above_graph = !self.preview_above_graph;
                    if self.preview_above_graph {
                        cx.show_pane("nodes");
                        cx.show_pane("graph");
                    }
                }
                // Last, as over a material of the disc.
                bar::gap(ui);
                if let Some(n) = bar::centred(ui, size::field(), || tabs::switch(ui, "material-view", &VIEWS, usize::from(form))) {
                    self.graph_as_form = n == 1;
                    if above {
                        cx.show_pane("graph");
                    }
                }
            }
        });
    }

    /// The bar over a material of the disc.
    fn disc_tools(&mut self, cx: &mut Cx<'_, '_>, id: TagId) {
        let ui = cx.ui;
        const VIEWS: [(&str, &str); 2] = [
            ("Graph", "Edit a graph of this material. It saves separately and runs in the Studio preview"),
            ("Form", "Its pictures, colours and numbers"),
        ];
        const IDS: [&str; 2] = ["material-view-1", "material-view-0"];
        let reach = ui.calc_text_size(tag::reach::WORDS)[0].ceil() + size::MATERIAL_SCOPE + 2.0 * bar::next_width();
        let views = tabs::switch_width(ui, &VIEWS);
        let show_scope = cx.room[0] >= reach + views + size::TOOL + 2.0 * bar::next_width();
        let wide = views + if show_scope { reach } else { 0.0 };
        bar::tools(ui, "material-tag-tools-more", cx.room[0], wide, |end, _| match end {
            bar::End::Left => {
                if !show_scope {
                    tag::reach::draw(ui, cx.app, &mut cx.studio.tags, id, size::MATERIAL_SCOPE, Bound::None, cx.actions);
                }
            }
            bar::End::Right => {
                if show_scope {
                    bar::said(ui, tag::reach::WORDS);
                    bar::next(ui);
                    tag::reach::draw(ui, cx.app, &mut cx.studio.tags, id, size::MATERIAL_SCOPE, Bound::None, cx.actions);
                    bar::next(ui);
                }
                let why = self.disc.doc.as_ref().and_then(|d| d.as_ref().err()).map(String::as_str);
                let pick = bar::centred(ui, size::field(), || {
                    tabs::named_choices(ui, "material-view", &IDS, &VIEWS, &[why, None], if self.disc_as_nodes { usize::MAX } else { 1 }, None)
                });
                if pick == Some(0) {
                    self.graph_as_form = false;
                    let source = (cx.app.art_map(), id);
                    let graph = cx.app.shader_graphs.all().iter().rev().find(|g| g.source.as_ref() == Some(&source));
                    let action = graph.map_or(Action::Material(MaterialAction::MakeGraph(id)), |g| {
                        Action::Go(crate::app::shell::Dest::Key(format!("material:{}", g.id)))
                    });
                    cx.actions.push(action);
                } else if pick == Some(1) {
                    self.disc_as_nodes = false;
                }
            }
        });
    }

    fn disc_document(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let ui = cx.ui;
        let room = cx.room;
        let canvas = Area::here(ui, room);
        if let Some(Err(why)) = &self.disc.doc {
            let act = Some(("Open its fields", "Shows every field of the tag by its name"));
            if feedback::empty(ui, "material-closed", Icon::Warning, "This material does not open here", why, act, room) {
                tag::show(cx.app, "data");
            }
            return;
        }
        let paths = self.disc.pictures();
        let paths: Vec<_> = paths.iter().map(String::as_str).collect();
        self.form.thumbs = self.preview.pictures(cx.app, cx.gpu, &paths);
        if !self.disc_as_nodes {
            self.form.draw(cx, &mut self.disc, tag);
            return;
        }
        canvas.draw(ui, |area| {
            if let Err(why) = self.disc.draw_nodes(cx, area.size(), &self.form.thumbs) {
                feedback::empty(ui, "material-no-nodes", Icon::Warning, "Its nodes cannot be shown", &why, None, area.size());
                return;
            }
            glass_note(ui, area, Stick::BottomLeft, "material-reads", Some(Level::Info), &[
                ("To read, not to change", t::TEXT), ("Its values are in the pane beside", t::DIM),
            ]);
        });
    }

    /// Whether a curve of the tag is open, and its pane in front the first
    /// time it is.
    fn follow_curve(&mut self, cx: &mut Cx<'_, '_>) {
        let open = fields::curve::is_open(&cx.studio.tags.panel);
        // Its pane is there from the frame after it opens.
        if open && self.curve && !self.curve_shown {
            cx.show_pane("curve");
        }
        self.curve_shown = open && self.curve;
        self.curve = open;
    }
}

/// Keep a shared glass label against the edge of a stage or graph.
fn glass_note(ui: &Ui, area: Area, edge: Stick, id: &str, level: Option<Level>, parts: &[(&str, [f32; 4])]) {
    let wide = glass_width(ui, level, parts);
    let label = area.inset(edge, [wide, size::CHIP], Pad::all(space::EDGE));
    label.overlay(ui, |slot| {
        let (at, end) = slot.corners();
        if slot.width() < wide {
            ui.with_clip_rect(at, end, true, || on_glass(ui, id, at, level, parts));
        } else {
            on_glass(ui, id, at, level, parts);
        }
    });
}

fn graph_preview(cx: &mut Cx<'_, '_>, id: u64, sheet: &Sheet, preview: &mut Preview, ball: &mut Preview, above: bool) {
    let identity = cx.app.shader_graphs.get(id).ok().and_then(|g| g.path.as_ref()).map(|path| format!("graph:{}", path.display()));
    if let Some(identity) = identity {
        preview.with_restart(cx, &identity, |preview, cx| preview.graph(cx, id, sheet, &sheet.graph.name, ball, above));
    } else {
        preview.graph(cx, id, sheet, &sheet.graph.name, ball, above);
    }
}

impl Screen for Material {
    fn id(&self) -> &'static str {
        "material"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        front(app, page).is_some()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(at) = front(app, app.front_page()).filter(|at| *at != Front::Missing) else { return Vec::new() };
        let mut preview = Pane::new("preview", "Preview", Icon::Show, Place::Right);
        let mut properties = Pane::new("properties", "Properties", Icon::Settings, Place::Below).size(size::MATERIAL_FOOT);
        match at {
            Front::Graph(id) => {
                let mut panes = vec![Pane::new("nodes", "Nodes", Icon::Material, Place::Left)];
                let started = self.sheets.get(&id).is_some_and(|sheet| !sheet::is_new_of(app, id, sheet));
                if self.preview_above_graph && started {
                    properties = Pane::new("properties", "Properties", Icon::Settings, Place::Right);
                    let title = if self.graph_as_form { "Form" } else { "Graph" };
                    panes.push(Pane::new("graph", title, Icon::Graph, Place::Foot).size_when_front(size::MATERIAL_PREVIEW));
                } else {
                    preview.top_height = Some(size::MATERIAL_PREVIEW + size::PANE_TITLE);
                    panes.push(preview);
                }
                panes.push(properties);
                panes.push(Pane::new("material-changes", "Changes", Icon::Undo, properties.place));
                if app.shader_graphs.get(id).is_ok_and(|g| g.source.as_ref().is_some_and(|(map, _)| *map == app.art_map())) {
                    panes.push(Pane::new("used-by", "Used by", Icon::Link, properties.place));
                }
                panes.push(Pane::new("history", "History", Icon::Clock, properties.place));
                if (self.preview_above_graph && started) || self.sheets.get(&id).is_some_and(|sheet| !sheet.wrong.is_empty()) {
                    panes.push(Pane::new("problems", "Problems", Icon::Warning, Place::Foot).size_when_front(size::MATERIAL_PROBLEMS));
                }
                panes
            }
            _ => {
                let mut panes = vec![preview];
                if self.disc_as_nodes {
                    panes.push(properties);
                }
                if self.curve {
                    panes.push(Pane::new("curve", "Curve", Icon::Curve, Place::Below));
                }
                panes.extend(tag::side::panes(SHAD, false).into_iter().filter(|p| matches!(p.id, "changes" | "used-by" | "history")));
                // Behind the preview: few read it, so it takes no room.
                panes.push(Pane::new("code", "Code", Icon::Text, Place::Right));
                panes
            }
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        if matches!(front(app, app.front_page()), Some(Front::Disc(_))) {
            return self.beside.note(id);
        }
        if id == "material-changes" && let Some(Front::Graph(graph)) = front(app, app.front_page()) {
            let open = app.shader_graphs.get(graph).ok()?;
            return open.is_changed().then(|| node::changes(&open.kept, open.doc.graph()).len().to_string());
        }
        let sheet = self.sheet(app).filter(|_| id == "problems")?;
        (!sheet.wrong.is_empty()).then(|| sheet.wrong.len().to_string())
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id != "properties" {
            return None;
        }
        match front(app, app.front_page())? {
            Front::Graph(id) => {
                let sheet = self.sheets.get(&id)?;
                let picked = sheet.picked();
                let [node] = picked.as_slice() else { return None };
                Some(sheet.graph.node(*node)?.title().to_owned())
            }
            Front::Disc(tag) if self.disc.is_open(app, tag) => self.disc.picked().map(|(_, name, _)| name.to_owned()),
            _ => None,
        }
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Left).then_some(if self.preview_above_graph { "nodes" } else { "library" })
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        match self.ready(cx) {
            Some(Front::Graph(id)) => {
                let Some(sheet) = self.sheets.get_mut(&id) else { return };
                match pane {
                    "nodes" => {
                        let pending = cx.actions.len();
                        sheet.inventory(cx, id, &mut self.preview, self.graph_as_form);
                        if self.preview_above_graph && cx.actions.len() > pending {
                            cx.show_pane("graph");
                        }
                    }
                    "preview" => {
                        graph_preview(cx, id, sheet, &mut self.preview, &mut self.ball, false);
                    }
                    "graph" => {
                        if self.graph_as_form {
                            self.side.form(cx, id, sheet);
                        } else {
                            let small = self.preview.small(cx.app, cx.gpu, &sheet.graph);
                            let area = Area::here(cx.ui, cx.room);
                            sheet.draw(cx, id, area, &mut self.clip, true, &|n| small.get(&n).copied());
                            self.hint = sheet.view.why.clone();
                        }
                    }
                    "material-changes" => node::show_changes(cx, id, sheet),
                    "history" => node::history(cx, id),
                    "used-by" => {
                        let users = self.disc.users(cx.app);
                        if users.is_empty() {
                            node::words_in(cx.ui, if self.disc.users_known() { "No object in this level uses the original material" } else { "Finding what uses the original material…" });
                        }
                        for (tag, name) in users {
                            let key = format!("source-user-{}", tag.0);
                            if crate::ui::kit::row::Row::new(&key, words::leaf(&name)).icon(Icon::Show)
                                .does("Show the graph on this object that uses the original material").show(cx.ui).clicked
                            {
                                self.preview.stand_on(scenario_edit::native_view::preview::Shape::Object(tag));
                            }
                        }
                    }
                    "problems" => problems::draw(cx, id, sheet, self.preview_above_graph),
                    _ => {
                        let left = cx.app.shader_graphs.get(id).map(|g| g.left.clone()).unwrap_or_default();
                        self.side.draw(cx, id, sheet, &left, &mut self.preview);
                    }
                }
            }
            Some(Front::Disc(tag)) => match pane {
                "preview" => {
                    let identity = cx.app.page_key(cx.page);
                    self.preview.with_restart(cx, &identity, |preview, cx| preview.disc(cx, tag, &mut self.disc, &mut self.disc_as_nodes));
                },
                "changes" | "used-by" | "history" => {
                    if let Some(entry) = cx.app.shown_tags().tag(tag).cloned() {
                        self.beside.draw(pane, cx, &entry);
                    }
                }
                "curve" => inset(cx, "curve", |cx| {
                    fields::curve::panel(cx.ui, cx.app.shown_tags(), &mut cx.studio.tags.panel, cx.actions);
                }),
                "code" => match &self.disc.read {
                    Some(Ok(read)) => inset(cx, "code", |cx| fields::shader::code(cx.ui, cx.app, read, &mut self.code, cx.actions)),
                    Some(Err(why)) => node::words_in(cx.ui, why),
                    None => node::words_in(cx.ui, "Reading it\u{2026}"),
                },
                _ => self.form.side(cx, &mut self.disc, tag),
            },
            _ => {}
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: !matches!(front(app, app.front_page()), None | Some(Front::Missing)), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        match self.ready(cx) {
            Some(Front::Graph(id)) => self.graph_tools(cx, id),
            Some(Front::Disc(tag)) => self.disc_tools(cx, tag),
            _ => {}
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // The keys of a tag's form are for its own fields, not for these.
        interact::panel(cx.ui, interact::Panel::Page);
        self.hint = None;
        match self.ready(cx) {
            Some(Front::Graph(id)) => {
                let Some(sheet) = self.sheets.get_mut(&id) else { return };
                if sheet::is_new_of(cx.app, id, sheet) {
                    let name = sheet.graph.name.clone();
                    return start::draw(cx, id, &name, sheet, &mut self.preview);
                }
                let ui = cx.ui;
                let room = cx.room;
                if self.preview_above_graph {
                    still(ui, "##pane-preview", room, || graph_preview(cx, id, sheet, &mut self.preview, &mut self.ball, true));
                } else if self.graph_as_form {
                    self.side.form(cx, id, sheet);
                } else {
                    let small = self.preview.small(cx.app, cx.gpu, &sheet.graph);
                    sheet.draw(cx, id, Area::here(ui, room), &mut self.clip, false, &|n| small.get(&n).copied());
                    self.hint = sheet.view.why.clone();
                }
            }
            Some(Front::Disc(tag)) => {
                self.disc_document(cx, tag);
                self.follow_curve(cx);
            }
            Some(Front::Missing) => tag::missing(cx),
            None => {}
        }
    }

    fn status(&self, app: &App) -> Status {
        match front(app, app.front_page()) {
            Some(Front::Graph(id)) => {
                let sheet = self.sheets.get(&id);
                let errors = sheet.map_or(0, Sheet::errors);
                let mut cells = Vec::new();
                if errors > 0 {
                    cells.push(Cell { id: "problems", words: frame::plural(errors, "error", "errors"), does: "Shows what is wrong with the material", acts: true });
                }
                cells.push(Cell {
                    id: "graph-live", words: "Preview in Studio".to_owned(), acts: false,
                    does: "The game cannot load this graph. The Studio preview keeps the last version that worked",
                });
                if let Some(part) = self.preview.selected_part() {
                    cells.push(Cell { id: "part", words: format!("On the {part} only"), does: "Only this part wears the material in the preview", acts: false });
                }
                let hint = self.hint.clone()
                    .or_else(|| sheet.and_then(|s| s.picture_problem_status(app)))
                    .unwrap_or_else(|| if self.preview_above_graph {
                        "Drag a wire onto a dot to join it. Shift+A searches nodes. F fits the selection.".to_owned()
                    } else {
                        "Drag from a dot to join two nodes. Drop it on nothing to add one there.".to_owned()
                    });
                Status { hint, cells }
            }
            Some(Front::Disc(tag)) => {
                let hint = if self.disc_as_nodes { "Pick a node to see its values." } else { "Press a curve to draw it. Drag a number to change it." };
                Status { hint: hint.to_owned(), cells: tag::cells(app, tag) }
            }
            _ => Status::default(),
        }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match (id, front(cx.app, cx.page)) {
            ("problems", Some(Front::Graph(_))) => cx.show_pane("problems"),
            ("problems", _) => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            ("live", _) => tag::show(cx.app, "live"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use shader_edit::graph::Kind;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};

    fn frames(h: &mut Headless, app: &mut App, n: usize) {
        for _ in 0..n {
            h.frame(app, 1.0 / 60.0).unwrap();
        }
    }

    fn click(h: &mut Headless, app: &mut App, on: &str) {
        h.step(app, &Step::Click(on.into(), Mouse::Left)).unwrap_or_else(|e| panic!("{on}: {e}"));
        frames(h, app, 2);
    }

    #[test]
    fn a_new_material_starts_from_a_card_and_is_edited() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.dispatch(Action::Material(MaterialAction::New(None)));
        let id = app.shader_graphs.all()[0].id;
        assert_eq!(app.front_page(), Page::Doc(Doc::Material(id)));
        frames(&mut h, &mut app, 3);
        assert!(h.scene.find("screen-material>###material-start-7").is_ok(), "eight cards");
        let metal = Template::ALL.iter().position(|t| *t == Template::Metal).unwrap();
        click(&mut h, &mut app, &format!("screen-material>###material-start-{metal}"));
        let graph = |app: &App| app.shader_graphs.get(id).unwrap().doc.graph().clone();
        assert_eq!(graph(&app).name, "Metal");
        assert!(graph(&app).nodes.len() > 3);
        assert!(h.scene.find("screen-material>###material-start-0").is_err(), "the sheet is in their place");

        let rect = |name| h.scene.find(name).unwrap().0;
        let library = rect("win:###pane-material-library");
        let document = rect("win:###screen-material");
        let preview = rect("win:###pane-material-preview");
        let properties = rect("win:###pane-material-properties");
        assert!(library[2] <= document[0] && document[2] <= preview[0]);
        assert_eq!(preview[0], properties[0]);
        assert_eq!(preview[3] + size::PANE_GAP, properties[1]);
        assert_eq!(preview[3] - preview[1], size::MATERIAL_PREVIEW + size::PANE_TITLE);
        assert!(h.scene.find("pane-material-preview>###material-stage").is_ok());
        assert!(h.scene.find("screen-material>###material-stage").is_err());

        app.frame.panes.edit("material").show("nodes", Place::Left);
        frames(&mut h, &mut app, 2);
        let before = graph(&app);
        click(&mut h, &mut app, "pane-material-nodes>###graph-add-Tint");
        let added = graph(&app);
        assert_eq!(added.node(before.next_id()).unwrap().kind, Kind::Tint);
        assert_eq!(added.wires, before.wires);
        assert!(app.shader_graphs.step(id, false).unwrap());
        assert_eq!(graph(&app), before);
        frames(&mut h, &mut app, 2);

        // In Form the list navigates the existing nodes. Graph offers kinds to add.
        click(&mut h, &mut app, "tools-material>###material-view-1");
        let picked = graph(&app).nodes[1].id.0;
        let inventory = format!("pane-material-nodes>###graph-node-{picked}");
        app.frame.panes.edit("material").show("nodes", Place::Left);
        frames(&mut h, &mut app, 2);
        click(&mut h, &mut app, &inventory);
        assert!(h.scene.find(&inventory).is_ok());
        assert_eq!(graph(&app).name, "Metal");
        // The bar, the panes and the form are there, and the form's rows
        // are the document's values.
        for part in ["tools-material>##material-add", "###material-stage", "pane-material-properties>###node-name-name"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        let surface = graph(&app).surface().unwrap().id;
        let row = format!("screen-material>###material-form-{}", surface.0);
        assert!(h.scene.find(&row).is_ok(), "{row}");
    }

    #[test]
    fn what_is_wrong_is_listed_and_put_right() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.dispatch(Action::Material(MaterialAction::New(Some(Template::Metal))));
        let id = app.shader_graphs.all()[0].id;
        // A node nothing reads: a warning with its own way out.
        app.dispatch(sheet::edit(id, vec![Op::Add { kind: Kind::Number, at: [0.0, 900.0] }]));
        frames(&mut h, &mut app, 3);
        let count = app.shader_graphs.get(id).unwrap().doc.graph().nodes.len();
        let rows = h.scene.items.iter().filter(|i| i.label.contains("###material-problem-")).count();
        assert!(rows > 0, "the pane is in front at the foot");
        let last = h.scene.items.iter().rfind(|i| i.label.starts_with("Nothing uses")).expect("its row").label.clone();
        let own = last.rsplit_once("###").unwrap().1.to_owned();
        click(&mut h, &mut app, &format!("###{own}-fix"));
        assert_eq!(app.shader_graphs.get(id).unwrap().doc.graph().nodes.len(), count - 1);
    }
}
