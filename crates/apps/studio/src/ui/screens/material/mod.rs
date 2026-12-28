//! A material (docs/apps/studio/design/material.md): one of our own as
//! nodes on a sheet ([`sheet`]) or their values as a form ([`node`]), or
//! one of the disc's as a form ([`form`]) or as nodes to read ([`disc`]).
//! Beside it the preview, what is picked, what is wrong and the code.

mod disc;
mod form;
mod node;
mod preview;
mod problems;
mod sheet;
mod start;
mod words;

use std::collections::BTreeMap;

use map::TagId;
use shader_edit::graph::{Clip, Kind, Op, Template};

use self::disc::Disc;
use self::preview::Preview;
use self::sheet::Sheet;
use super::parts::{on_glass, open_tag};
use super::tag;
use crate::app::frame;
use crate::app::material::MaterialAction;
use crate::app::shader::SHAD;
use crate::app::shell::Page;
use crate::app::{Action, App, Doc};
use crate::fields;
use crate::fields::shader::CodeUi;
use crate::theme;
use crate::ui::interact;
use crate::ui::picture_actions;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{mid, text};
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// The preview's height with its title and its tools.
const PREVIEW_H: f32 = 316.0;
const STARTS_W: f32 = 128.0;
const REACH_W: f32 = 200.0;
/// Under this the words before the lists go.
const NARROW: f32 = 760.0;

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
    disc: Disc,
    form: form::Form,
    code: CodeUi,
    /// A graph shows as a form, and a disc material as nodes.
    graph_as_form: bool,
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
            disc: Disc::default(),
            form: form::Form::default(),
            code: CodeUi::default(),
            graph_as_form: false,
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
                self.preview.settle_ours();
                if cx.app.shader_graphs.compare.as_ref().is_some_and(|(graph, _, _)| *graph == id)
                    && let Some((_, map, tag)) = cx.app.shader_graphs.compare.take()
                    && map == cx.app.art_map()
                {
                    self.preview.stand_on(scenario_edit::native_view::preview::Shape::Object(tag));
                }
                if self.preview.playing { self.preview.seconds += cx.ui.io().delta_time(); }
                let sheet = self.sheets.entry(id).or_insert_with(Sheet::new);
                sheet.settle(cx.ui);
                sheet.follow(cx.app, id, cx.ui.time());
                if let Some(node) = sheet.reveal_limit.take() {
                    sheet.go(node);
                    cx.show_pane("problems");
                }
                if let Some((node, problems)) = cx.app.shader_graphs.take_pick(id) {
                    sheet.go(node);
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
        let [x, y] = ui.cursor_screen_pos();
        let width = cx.room[0] - 2.0 * space::ICON;
        let form = self.graph_as_form;
        let away = form.then_some("Show the graph first");
        let full = words::full(&sheet.graph, &Kind::Number);
        let none = away.or(sheet.loose().is_empty().then_some("Pick a node first"));
        if Tool::new("material-add", Icon::Add, "Add a node", "Opens the list of nodes").key(Bound::Own("Shift+A")).off(away.or(full)).show(ui) {
            sheet.wants_add = true;
        }
        bar::gap(ui);
        if Tool::new("material-duplicate", Icon::Duplicate, "Duplicate", "A copy of what is picked, beside it").key(Bound::Own("Cmd+D")).off(none).show(ui) {
            sheet.duplicate(cx.app, id, cx.actions);
        }
        bar::next(ui);
        if Tool::new("material-delete", Icon::Delete, "Delete", "Takes out what is picked, with its lines").key(Bound::Own("Delete")).off(none).show(ui) {
            sheet.delete(id, cx.actions);
        }
        bar::next(ui);
        if Tool::new("material-group", Icon::Group, "Group", "Frames what is picked together, under a name").off(none).show(ui) {
            sheet.group(id, cx.actions);
        }
        bar::gap(ui);
        if Tool::new("material-fit", Icon::Fit, "Fit", "Shows what is picked, or everything").key(Bound::Own("F")).off(away).show(ui) {
            sheet.view.fit(true);
        }
        bar::next(ui);
        if Tool::new("material-sort", Icon::Sort, "Put in order", "Lays the nodes out from what feeds to the surface").off(away).show(ui) {
            let nodes = if sheet.view.picked.len() > 1 { sheet.picked() } else { Vec::new() };
            cx.actions.push(sheet::edit(id, vec![sheet.graph.tidy(&nodes)]));
        }

        bar::gap(ui);
        let target = picture_actions::material(format!("graph:{id}"));
        picture_actions::tool(ui, "material-graph-maker", size::TOOL, &target, cx.actions);

        const VIEWS: [(&str, &str); 2] = [("Graph", "The material as nodes joined by lines"), ("Form", "Every node's values, one under another")];
        let mut right = x + width - tabs::switch_width(ui, &VIEWS);
        ui.set_cursor_screen_pos([right, y]);
        if let Some(n) = tabs::switch(ui, "material-view", &VIEWS, usize::from(form)) {
            self.graph_as_form = n == 1;
        }
        // Once there is something in it, starting over is asked for here.
        right -= space::WORD + STARTS_W;
        if width >= NARROW * 0.6 && !sheet::is_new_of(cx.app, id, sheet) {
            ui.set_cursor_screen_pos([right, y]);
            let mut names: Vec<&str> = Template::ALL.iter().map(|t| t.label()).collect();
            names.push("Empty");
            let tip = Tip::new("Start over from", "Puts one of the starts in its place. Undo brings this one back");
            if let Some(n) = Combo::new("material-from", tip, "Start over", STARTS_W).bar().icon(Icon::Material).choose(ui, &names, usize::MAX) {
                cx.actions.push(sheet::edit(id, vec![Op::Start { template: Template::ALL.get(n).copied() }]));
                sheet.view.fit(false);
            }
        }
    }

    /// The bar over a material of the disc.
    fn disc_tools(&mut self, cx: &mut Cx<'_, '_>, id: TagId) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let width = cx.room[0] - 2.0 * space::ICON;
        let wide = width >= NARROW;
        let why = match &self.disc.doc {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        };
        let words = if wide { "Make it a graph" } else { "Graph it" };
        let button = Button::new("material-make-graph", words, "Builds the nodes that match it, as a new material of your own").icon(Icon::Graph).off(why.as_deref());
        ui.set_cursor_screen_pos([x, mid(y, size::TOOL, size::BUTTON)]);
        if button.show(ui) {
            cx.actions.push(Action::Material(MaterialAction::MakeGraph(id)));
        }
        let mut left = x + button.natural(ui) + space::WORD;
        if let Some(entry) = cx.app.shown_tags().tag(id) {
            let target = picture_actions::material(format!("shad:{}", entry.name));
            ui.set_cursor_screen_pos([left, y]);
            picture_actions::tool(ui, "material-tag-maker", size::TOOL, &target, cx.actions);
            left += size::TOOL + space::WORD;
        }

        const VIEWS: [(&str, &str); 4] = [
            ("Form", "Its pictures, colours and numbers"),
            ("Graph", "What reads what, as nodes"),
            ("Fields", "Every field of the tag, by its name"),
            ("Bytes", "The bytes the game reads"),
        ];
        let mut right = x + width - tabs::switch_width(ui, &VIEWS);
        ui.set_cursor_screen_pos([right, y]);
        match tabs::switch(ui, "material-view", &VIEWS, usize::from(self.disc_as_nodes)) {
            Some(n @ (0 | 1)) => self.disc_as_nodes = n == 1,
            Some(2) => tag::show(cx.app, "data"),
            Some(_) => tag::show(cx.app, "bytes"),
            None => {}
        }
        right -= space::WORD + REACH_W;
        if right > left {
            ui.set_cursor_screen_pos([right, y]);
            tag::reach::draw(ui, cx.app, &mut cx.studio.tags, id, REACH_W, Bound::None, cx.actions);
            let w = ui.calc_text_size(tag::reach::WORDS)[0].ceil() + space::FIELD;
            if right - w > left {
                text(ui, &theme::paint(), right - w, y, size::TOOL, w, t::DIM, tag::reach::WORDS);
            }
        }
    }

    fn disc_document(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let ui = cx.ui;
        let room = cx.room;
        let corner = ui.cursor_screen_pos();
        if let Some(Err(why)) = &self.disc.doc {
            let act = Some(("Open its fields", "Shows every field of the tag by its name"));
            if feedback::empty(ui, "material-closed", Icon::Warning, "This material does not open here", why, act, room) {
                tag::show(cx.app, "data");
            }
            return;
        }
        if !self.disc_as_nodes {
            let paths: Vec<String> = self.disc.pictures();
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            self.form.thumbs = self.preview.pictures(cx.app, cx.gpu, &paths);
            self.form.draw(cx, &mut self.disc, tag);
            return;
        }
        if let Err(why) = self.disc.draw_nodes(cx, room) {
            feedback::empty(ui, "material-no-nodes", Icon::Warning, "Its nodes cannot be shown", &why, None, room);
            return;
        }
        let at = [corner[0] + space::EDGE, corner[1] + room[1] - space::EDGE - size::TOOL];
        on_glass(ui, "material-reads", at, Some(Level::Info), &[("To read, not to change", t::TEXT), ("Its values are in the pane beside", t::DIM)]);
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

impl Screen for Material {
    fn id(&self) -> &'static str {
        "material"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        front(app, page).is_some()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(at) = front(app, app.front_page()).filter(|at| *at != Front::Missing) else { return Vec::new() };
        let mut panes = vec![Pane::new("preview", "Preview", Icon::Show, Place::Right).size(PREVIEW_H)];
        let properties = Pane::new("properties", "Properties", Icon::Settings, Place::Below);
        match at {
            Front::Graph(_) => panes.extend([Pane::new("nodes", "Nodes", Icon::Material, Place::Left), properties, Pane::new("problems", "Problems", Icon::Warning, Place::Foot)]),
            _ => {
                if self.disc_as_nodes {
                    panes.push(properties);
                }
                if self.curve {
                    panes.push(Pane::new("curve", "Curve", Icon::Curve, Place::Below));
                }
                // Behind the preview: few read it, so it takes no room.
                panes.push(Pane::new("code", "Code", Icon::Text, Place::Right).size(PREVIEW_H));
            }
        }
        panes
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let sheet = self.sheet(app).filter(|_| id == "problems")?;
        (!sheet.wrong.is_empty()).then(|| sheet.wrong.len().to_string())
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        match self.ready(cx) {
            Some(Front::Graph(id)) => {
                let Some(sheet) = self.sheets.get_mut(&id) else { return };
                match pane {
                    "nodes" => sheet.inventory(cx, &mut self.preview),
                    "preview" => {
                        let name = sheet.graph.name.clone();
                        let path = cx.app.shader_graphs.get(id).ok().and_then(|g| g.path.as_ref()).cloned();
                        if let Some(path) = path {
                            let identity = format!("graph:{}", path.display());
                            self.preview.with_restart(cx, &identity, |preview, cx| preview.graph(cx, sheet, &name, &mut self.ball));
                        } else {
                            self.preview.graph(cx, sheet, &name, &mut self.ball);
                        }
                    }
                    "problems" => problems::draw(cx, id, sheet),
                    _ => {
                        let left = cx.app.shader_graphs.get(id).map(|g| g.left.clone()).unwrap_or_default();
                        self.side.draw(cx, id, sheet, &left);
                    }
                }
            }
            Some(Front::Disc(tag)) => match pane {
                "preview" => {
                    let identity = cx.app.page_key(cx.page);
                    self.preview.with_restart(cx, &identity, |preview, cx| preview.disc(cx, &mut self.disc));
                },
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
                if self.graph_as_form {
                    return self.side.form(cx, id, sheet);
                }
                let small = self.preview.small(cx.app, cx.gpu, &sheet.graph);
                let room = cx.room;
                sheet.draw(cx, id, room, &mut self.clip, &|n| small.get(&n).copied());
                self.hint = sheet.view.why.clone();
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
                let hint = self.hint.clone().unwrap_or_else(|| "Drag from a dot to join two nodes. Drop it on nothing to add one there.".to_owned());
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

        let picked = graph(&app).nodes[0].id.0;
        let inventory = format!("pane-material-nodes>###graph-node-{picked}");
        click(&mut h, &mut app, &inventory);
        assert!(h.scene.find(&inventory).is_ok());
        assert_eq!(graph(&app).name, "Metal");
        // The bar, the panes and the form are there, and the form's rows
        // are the document's values.
        for part in ["tools-material>##material-add", "pane-material-preview>###material-stage", "pane-material-properties>###node-name-name"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        click(&mut h, &mut app, "tools-material>###material-view-1");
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
