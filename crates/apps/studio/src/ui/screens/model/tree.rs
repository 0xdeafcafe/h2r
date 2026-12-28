//! What the model is made of, in the Model pane: its parts, what the look
//! carries, its points, materials and bones, and the tags it goes by. A part
//! picked here is picked everywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dear_imgui_rs::Ui;
use map::TagId;

use super::parts::{class_of, find, short};
use super::picture::View;
use super::{Desk, Facts};
use crate::app::model_view::SetupEdit;
use crate::app::{Action, tag_api};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::row::{Row, RowHit, Rows};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;
use crate::ui::tags::class;

/// The tags a model goes by: the field of the model, and what it is to it.
const GOES_BY: [(&str, &str, &str); 3] = [
    ("collision_model", "What it bumps into", "The shapes other things and shots hit"),
    ("physics_model", "How it moves", "The shapes and joints it falls and rolls by"),
    ("animation", "Its clips", "The graph of every clip it plays"),
];

/// Groups that start folded are the long ones.
const FOLDED: [&str; 2] = ["materials", "bones"];

/// A tag a row opens: what it is called there, its words, what it is.
type Way = (String, String, &'static str);

#[derive(Default)]
pub(super) struct Tree {
    typed: String,
    /// The groups that are not as they start.
    flipped: BTreeSet<&'static str>,
    read: Option<((u64, TagId), Rc<Read>)>,
}

/// What is read from the tags, once for each change of them.
#[derive(Default)]
struct Read {
    materials: Vec<String>,
    ways: Vec<Way>,
    seats: BTreeMap<String, String>,
}

fn seats(app: &crate::app::App, f: &Facts) -> BTreeMap<String, String> {
    let doc = app.shown_tags();
    let vi = |id| doc.tag(id).is_some_and(|tag| tag.group.0 == *b"vehi");
    let mut donors = Vec::new();
    if vi(f.tag) {
        donors.push(f.tag);
    } else if let Some(model) = f.setup.target.hlmt {
        donors.extend(doc.tags().iter().filter(|tag| vi(tag.id) && app.model_of(tag.id) == Some(model)).map(|tag| tag.id));
    }
    let mut roles: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for tag in donors {
        let Ok(list) = crate::app::tag_structure::list(doc, tag, "seats") else { continue };
        let field = |name| list.child.fields.iter().find(|f| f.name == name);
        let (Some(marker), Some(flags), Some(ai)) = (field("seat_marker_name"), field("flags"), field("ai_seat_role")) else { continue };
        for i in 0..list.count {
            let at = list.address + i * list.child.size;
            let name = tag_api::value(doc, tag, at, marker);
            let Some(name) = name.as_str().filter(|s| !s.is_empty()) else { continue };
            let flags = tag_api::value(doc, tag, at, flags);
            let ai = tag_api::value(doc, tag, at, ai);
            if let Some(role) = crate::app::props::seat_role(&flags, &ai) {
                roles.entry(name.to_ascii_lowercase()).or_default().insert(role);
            }
        }
    }
    roles.into_iter().map(|(name, roles)| (name, roles.into_iter().collect::<Vec<_>>().join(", "))).collect()
}

impl Tree {
    fn read(&mut self, cx: &Cx<'_, '_>, f: &Facts) -> Rc<Read> {
        let doc = cx.app.shown_tags();
        let key = (doc.rev(), f.tag);
        if let Some((at, read)) = &self.read
            && *at == key
        {
            return read.clone();
        }
        let target = &f.setup.target;
        let mode = tag_api::read_tag(doc, target.mode).unwrap_or_default();
        let materials = mode["fields"]["materials"].as_array().map(|all| all.iter().map(|m| m["shader"].as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default();
        let model = target.hlmt.and_then(|id| tag_api::read_tag(doc, id).ok()).unwrap_or_default();
        let way = |(field, words, does): (&str, &str, &'static str)| {
            let tag = model["fields"][field].as_str()?;
            find(doc, tag).map(|_| (tag.to_owned(), words.to_owned(), does))
        };
        let read = Rc::new(Read { materials, ways: GOES_BY.into_iter().filter_map(way).collect(), seats: seats(cx.app, f) });
        self.read = Some((key, read.clone()));
        read
    }

    /// A group's row, and whether what is in it shows: while something is
    /// searched for, always.
    fn group(&mut self, ui: &Ui, id: &'static str, words: &str, icon: Icon, count: usize) -> bool {
        let open = !self.typed.trim().is_empty() || FOLDED.contains(&id) == self.flipped.contains(id);
        let note = count.to_string();
        let hit = Row::new(&format!("model-{id}"), words).icon(icon).note(&note).tree(0, Some(open)).does("Folds and opens the group").show(ui);
        if (hit.fold.is_some_and(|to| to != open) || hit.clicked) && !self.flipped.remove(id) {
            self.flipped.insert(id);
        }
        open
    }

    fn fits(&self, name: &str) -> bool {
        name.to_lowercase().contains(self.typed.trim().to_lowercase().as_str())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &mut View) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let read = self.read(cx, f);
        pane.top(size::PANE_TOOLS, |bar| self.tools(cx, f, desk, view, bar.width()));
        pane.search(|bar| find_model(ui, &mut self.typed, bar.width()));
        let list = pane.rest().pad(Pad { top: space::ICON, ..Pad::default() });
        list.scroll(ui, "##model-tree", |column| {
            column.put(|width| Rows::default().actions().within(ui, || {
                self.rows(cx, f, desk, view, &read, width);
            }));
        });
    }

    fn tools(&self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &mut View, width: f32) {
        let ui = cx.ui;
        let hidden = f.setup.regions.iter().any(|r| r.overridden && r.picked.is_none());
        let show_off = (!hidden).then_some("Nothing is hidden");
        let go_off = (desk.part.is_none() && desk.point.is_none()).then_some("Pick a part first");
        let (show, go) = tools(ui, width, show_off, go_off);
        if show {
            desk.edit(cx.app, f, SetupEdit::Reset);
        }
        if go {
            view.frame(cx, f, desk.part.clone().as_deref(), desk.point.clone().as_deref());
        }
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &mut View, read: &Read, width: f32) {
        let ui = cx.ui;
        let points: Vec<String> = view.points().map(str::to_owned).collect::<BTreeSet<_>>().into_iter().collect();
        let bones = view.bones();
        let mut shown = self.parts(cx, f, desk, view);
        shown += self.fitted(cx, f, desk);
        shown += self.points(ui, desk, &points, &read.seats);
        shown += self.materials(cx, &read.materials);
        shown += self.bones(cx, &bones);
        shown += self.ways(cx, &read.ways);
        if shown == 0 {
            feedback::empty(ui, "model-find-none", Icon::Search, "Nothing by that name", "Search for part of the name of a part, a point, a material or a bone", None, [width, 5.0 * size::ROW]);
        }
    }

    fn parts(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, view: &mut View) -> usize {
        let ui = cx.ui;
        let rows: Vec<_> = f.setup.regions.iter().filter(|r| self.fits(&r.name)).collect();
        if rows.is_empty() || !self.group(ui, "parts", "Parts", Icon::Crate, rows.len()) {
            return rows.len();
        }
        for r in &rows {
            let shown = r.picked.is_some();
            let on = desk.part.as_deref() == Some(&r.name);
            let id = format!("model-part-{}", r.name);
            let mut does = "A part of the model. A press picks it, a double click goes to it".to_owned();
            if let Some(version) = &r.picked {
                does.push_str(&format!(". Shows {version}"));
            }
            let row = Row::new(&id, &r.name).icon(Icon::Crate).tree(1, None).selected(on, cx.focused).dim(!shown).does(&does);
            let row = if shown {
                row.eye(true, "Hide it", "Leaves the part out of the picture. The look keeps it")
            } else {
                row.eye(false, "Show it", "Puts the part back in the picture")
            };
            let hit = row.show(ui);
            if hit.clicked {
                desk.pick(Some(r.name.clone()));
            }
            if hit.opened {
                view.frame(cx, f, Some(&r.name), None);
            }
            if hit.trail {
                desk.edit(cx.app, f, SetupEdit::Show { region: r.name.clone(), visible: !shown });
            }
        }
        rows.len()
    }

    /// What the look in the picture carries.
    fn fitted(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) -> usize {
        let ui = cx.ui;
        let Some(look) = f.look() else { return 0 };
        let rows: Vec<(&str, &str)> = look.objects.iter().filter_map(|o| Some((o.marker.as_str(), o.object.as_deref()?))).filter(|(at, what)| self.fits(at) || self.fits(short(what))).collect();
        if rows.is_empty() || !self.group(ui, "fitted", "Fitted", Icon::Vehicle, rows.len()) {
            return rows.len();
        }
        for (n, (point, what)) in rows.iter().enumerate() {
            let icon = what.split_once(':').map_or(Icon::Label, |(g, _)| class::icon(class_of(g)));
            let note = format!("at {point}");
            let on = desk.point.as_deref() == Some(*point);
            let id = format!("model-fitted-{n}");
            let hit = Row::new(&id, short(what)).icon(icon).note(&note).tree(1, None).selected(on, cx.focused).does("The look carries it. A press picks its point, a double click opens it").show(ui);
            if hit.clicked {
                desk.pick(None);
                (desk.point, desk.go) = (Some((*point).to_owned()), true);
            }
            opens(cx, &hit, what);
        }
        rows.len()
    }

    fn points(&mut self, ui: &Ui, desk: &mut Desk, points: &[String], seats: &BTreeMap<String, String>) -> usize {
        let rows: Vec<_> = points.iter().filter_map(|name| {
            let note = seats.get(&name.to_ascii_lowercase()).map_or("", String::as_str);
            (self.fits(name) || self.fits(note)).then_some((name, note))
        }).collect();
        if rows.is_empty() || !self.group(ui, "points", "Points", Icon::Target, rows.len()) {
            return rows.len();
        }
        for &(name, note) in &rows {
            let on = desk.point.as_ref() == Some(name);
            if Row::new(&format!("model-point-{name}"), name).icon(Icon::Target).note(note).tree(1, None).selected(on, true).does("A named point: a press shows it in the picture").show(ui).clicked {
                desk.pick(None);
                (desk.point, desk.go) = (Some(name.clone()), true);
            }
        }
        rows.len()
    }

    fn materials(&mut self, cx: &mut Cx<'_, '_>, materials: &[String]) -> usize {
        let ui = cx.ui;
        let rows: Vec<(usize, &String)> = materials.iter().enumerate().filter(|(_, m)| self.fits(short(m))).collect();
        if rows.is_empty() || !self.group(ui, "materials", "Materials", Icon::Material, rows.len()) {
            return rows.len();
        }
        for (n, shader) in &rows {
            let words = if shader.is_empty() { "None" } else { short(shader) };
            let hit = Row::new(&format!("model-material-{n}"), words).icon(Icon::Material).tree(1, None).does("What part of it is drawn with. A double click opens it").show(ui);
            opens(cx, &hit, shader);
        }
        rows.len()
    }

    fn bones(&mut self, cx: &mut Cx<'_, '_>, bones: &[(String, i16)]) -> usize {
        let ui = cx.ui;
        let rows: Vec<usize> = (0..bones.len()).filter(|n| self.fits(&bones[*n].0)).collect();
        if rows.is_empty() || !self.group(ui, "bones", "Bones", Icon::Bone, rows.len()) {
            return rows.len();
        }
        let searching = !self.typed.trim().is_empty();
        for n in &rows {
            let deep = if searching { 0 } else { depth(bones, *n) };
            let from = usize::try_from(bones[*n].1).ok().and_then(|p| bones.get(p)).map_or("the root", |p| p.0.as_str());
            let does = format!("Hangs from {from}");
            if Row::new(&format!("model-bone-{n}"), &bones[*n].0).icon(Icon::Bone).tree(1 + deep, None).does(&does).show(ui).clicked {
                cx.app.model_view.state.bones = true;
            }
        }
        rows.len()
    }

    /// The tags beside the render model that say how it bumps and moves.
    fn ways(&mut self, cx: &mut Cx<'_, '_>, ways: &[Way]) -> usize {
        let ui = cx.ui;
        let rows: Vec<&Way> = ways.iter().filter(|(_, words, _)| self.fits(words)).collect();
        for (tag, words, does) in &rows {
            let icon = tag.split_once(':').map_or(Icon::Label, |(g, _)| class::icon(class_of(g)));
            let hit = Row::new(&format!("model-way-{words}"), words).icon(icon).note(short(tag)).tree(0, None).does(does).show(ui);
            opens(cx, &hit, tag);
        }
        rows.len()
    }
}

pub(super) fn tools(ui: &Ui, width: f32, show_off: Option<&str>, go_off: Option<&str>) -> (bool, bool) {
    let (mut show, mut go) = (false, false);
    bar::pane_tools(ui, width, 0.0, |end| {
        if end != bar::End::Left {
            return;
        }
        show = Tool::new("model-show-all", Icon::Show, "Show every part", "Puts back the parts that were hidden from the picture").key(Bound::Own("Alt+H")).off(show_off).show(ui);
        bar::next(ui);
        go = Tool::new("model-go-to", Icon::Target, "Go to it", "Moves the picture until the part fills it").key(Bound::Own("F")).off(go_off).show(ui);
    });
    (show, go)
}

pub(super) fn find_model(ui: &Ui, value: &mut String, width: f32) {
    let tip = Tip::new("Search this model", "Shows only the parts, points, materials and bones with these words");
    search(ui, "model-find", tip, tip.name, value, width);
}

/// A row that was opened opens its tag beside this one.
fn opens(cx: &mut Cx<'_, '_>, hit: &RowHit, tag: &str) {
    if hit.opened
        && let Some(t) = find(cx.app.shown_tags(), tag)
    {
        cx.actions.push(Action::OpenTagBeside(t.id));
    }
}

/// How many bones are between `n` and its root.
fn depth(bones: &[(String, i16)], n: usize) -> usize {
    let up = |at: &usize| usize::try_from(bones.get(*at)?.1).ok();
    std::iter::successors(Some(n), up).take(bones.len()).count() - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bone_is_as_deep_as_it_hangs() {
        let bones: Vec<(String, i16)> = [("frame", -1), ("body", 0), ("arm", 1), ("leg", 0)].map(|(n, p)| (n.to_owned(), p)).into();
        assert_eq!([0, 1, 2, 3].map(|n| depth(&bones, n)), [0, 1, 2, 1]);
        // Two that hang from each other end all the same.
        let loops: Vec<(String, i16)> = [("a", 1), ("b", 0)].map(|(n, p)| (n.to_owned(), p)).into();
        assert_eq!(depth(&loops, 0), 1);
    }
}
