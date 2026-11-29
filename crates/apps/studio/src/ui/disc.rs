//! The Disc tag catalogue. Rows carry their map so identically numbered
//! tags in different maps always open the right document.
use std::collections::BTreeMap;

use dear_imgui_rs::{Condition, TreeNodeFlags, Ui};
use map::TagId;

use crate::app::disc::DiscAction;
use crate::app::disc_search::{DiscIndex, Grouping, Query, Relations};
use crate::app::{Action, App, Doc};
use crate::theme::{self, icon};

use super::{RowView, clipped_rows, map_list};

fn shown_map(app: &App) -> Option<&str> {
    app.shown_map_name()
}

#[derive(Default)]
struct Folder {
    children: BTreeMap<String, Folder>,
    tags: Vec<usize>,
    count: usize,
}

impl Folder {
    fn from_groups(groups: BTreeMap<String, Vec<usize>>) -> Self {
        let mut root = Self::default();
        for (path, tags) in groups {
            let mut at = &mut root;
            at.count += tags.len();
            for part in path.split(['\\', '/']).filter(|s| !s.is_empty()) {
                at = at.children.entry(part.to_owned()).or_default();
                at.count += tags.len();
            }
            at.tags.extend(tags);
        }
        root
    }
}

enum Groups {
    Folders(Folder),
    Sections(BTreeMap<String, Vec<usize>>),
}

struct Results {
    generation: u64,
    query: String,
    any: bool,
    grouping: Grouping,
    hits: Vec<usize>,
    groups: Option<Result<Groups, String>>,
    unreferenced: Option<Result<Vec<usize>, String>>,
}

#[derive(Default)]
pub(super) struct Browser {
    results: Option<Results>,
    /// Reverse links can require a complete walk of a map.
    links: Option<(u64, usize, Result<Relations, String>)>,
}

fn scanning(ui: &Ui, done: usize, total: usize) {
    ui.text_disabled(format!("Reading references · {done} of {total} maps"));
}

fn action(actions: &mut Vec<Action>, a: DiscAction) {
    actions.push(Action::Disc(a));
}

fn open(actions: &mut Vec<Action>, map: &str, tag: u32, field: Option<String>) {
    action(
        actions,
        DiscAction::Open {
            map: map.to_owned(),
            tag: TagId(tag),
            field,
        },
    );
}

fn map_picker(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let query = &app.disc.query;
    let selected = query.split_whitespace().find_map(|word| {
        let (key, value) = word.split_once(':')?;
        key.eq_ignore_ascii_case("in").then_some(value)
    });
    ui.set_next_item_width(-1.0);
    let Some(_open) = ui.begin_combo("##tag-map", selected.unwrap_or("All maps")) else {
        return;
    };
    let mut choose = |map: Option<&str>| {
        let mut terms: Vec<_> = query
            .split_whitespace()
            .filter(|s| {
                !s.split_once(':')
                    .is_some_and(|(key, _)| key.eq_ignore_ascii_case("in"))
            })
            .map(str::to_owned)
            .collect();
        if let Some(name) = map {
            terms.push(format!("in:{name}"));
        }
        action(
            actions,
            DiscAction::Search {
                query: terms.join(" "),
                any: app.disc.any,
            },
        );
    };
    if ui
        .selectable_config("All maps")
        .selected(selected.is_none())
        .build()
    {
        choose(None);
    }
    let entries = app.halo2_map_entries();
    if let Some(name) = app
        .loaded_map()
        .or_else(|| app.session.map_name())
        .filter(|name| {
            !entries
                .iter()
                .any(|entry| entry.stem.eq_ignore_ascii_case(name))
        })
        && ui
            .selectable_config(name)
            .selected(selected == Some(name))
            .build()
    {
        choose(Some(name));
    }
    let mut section = None;
    for entry in entries {
        map_list::section(ui, &mut section, entry.group);
        if ui
            .selectable_config(format!("{}###map-{}", entry.label, entry.stem))
            .selected(selected.is_some_and(|s| s.eq_ignore_ascii_case(entry.stem)))
            .build()
        {
            choose(Some(entry.stem));
        }
    }
}

fn title(group: Grouping) -> &'static str {
    match group {
        Grouping::Folders => "Folders",
        Grouping::Kind => "Kind",
        Grouping::Level => "Level / map",
        Grouping::UsedBy => "Used by",
    }
}

fn controls(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    map_picker(ui, app, actions);
    let state = &app.disc;
    let mut query = state.query.clone();
    ui.set_next_item_width(-1.0);
    ui.input_text("##tag-filter", &mut query)
        .hint(format!(
            "{} Find tags · group:weap in:lockout",
            icon::SEARCH
        ))
        .build();
    if query != state.query {
        action(
            actions,
            DiscAction::Search {
                query: query.clone(),
                any: state.any,
            },
        );
    }
    ui.set_next_item_width(ui.content_region_avail()[0].min(130.0));
    if let Some(_combo) = ui.begin_combo("##disc-grouping", title(state.grouping)) {
        for grouping in [
            Grouping::Folders,
            Grouping::Kind,
            Grouping::Level,
            Grouping::UsedBy,
        ] {
            if ui
                .selectable_config(title(grouping))
                .selected(grouping == state.grouping)
                .build()
            {
                action(actions, DiscAction::Group(grouping));
            }
        }
    }
    ui.same_line();
    let mode = if state.any { "OR" } else { "AND" };
    if ui.small_button(format!("{mode}###disc-match")) {
        action(
            actions,
            DiscAction::Search {
                query,
                any: !state.any,
            },
        );
    }
    ui.set_item_tooltip("Match all words (AND) or any word (OR).");
    ui.same_line();
    if state.value_job.is_some() || state.values.is_some() {
        let label = if state.value_job.is_some() {
            "Cancel"
        } else {
            "Tag names"
        };
        if ui.small_button(label) {
            action(actions, DiscAction::Names);
        }
    } else if ui.small_button("Find values") {
        action(actions, DiscAction::Values);
    }
}

pub(super) fn chip(ui: &Ui, text: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = ui.calc_text_size(text);
    let draw = ui.get_window_draw_list();
    draw.add_rect([x, y], [x + w + 8.0, y + h], theme::BAR_BG)
        .rounding(3.0)
        .filled(true)
        .build();
    draw.add_text([x + 4.0, y], theme::DIM, text);
    ui.dummy([w + 8.0, h]);
}

fn rows(
    ui: &Ui,
    app: &App,
    view: &RowView<'_>,
    index: &DiscIndex,
    hits: &[usize],
    actions: &mut Vec<Action>,
) {
    clipped_rows(ui, hits.len(), |i| {
        let row = hits[i];
        let t = &index.rows[row];
        let here = shown_map(app).is_some_and(|m| m.eq_ignore_ascii_case(&t.map));
        let tag = TagId(t.tag);
        let label = if let Some(entry) = here.then(|| view.doc.tag(tag)).flatten() {
            view.marked(entry, &t.name, "")
        } else {
            t.name.clone()
        };
        chip(ui, &t.group);
        ui.same_line();
        let issue = here.then(|| view.issues.tag_row(tag)).flatten();
        if super::inspector::marked_row(ui, label, issue, |label| {
            ui.selectable_config(format!("{label}  · {}###disc-tag-{row}", t.map))
                .selected(here && view.selected == Some(tag))
                .build()
        }) {
            open(actions, &t.map, t.tag, None);
        }
        if app
            .loaded_map()
            .or_else(|| app.session.map_name())
            .is_some_and(|m| m.eq_ignore_ascii_case(&t.map))
            && ui.is_item_hovered()
            && ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left)
        {
            actions.push(Action::OpenDoc(Doc::Tag(tag)));
        }
    });
}

fn folders(ui: &Ui, folder: &Folder, prefix: &str, expand: bool, draw: &mut impl FnMut(&[usize])) {
    for (name, sub) in &folder.children {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}\\{name}")
        };
        let mut node = ui
            .tree_node_config(format!(
                "{}  {name}  ({})###disc-dir-{path}",
                icon::FOLDER,
                sub.count
            ))
            .span_avail_width(true);
        if expand {
            node = node.opened(true, Condition::Always);
        }
        if let Some(_node) = node.push() {
            folders(ui, sub, &path, expand, draw);
        }
    }
    draw(&folder.tags);
}

impl Browser {
    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &App,
        view: &RowView<'_>,
        actions: &mut Vec<Action>,
    ) {
        controls(ui, app, actions);
        if let Some(error) = &app.disc.error {
            crate::ui::states::failed(ui, "The search could not run", error);
        }
        if app.disc.value_job.is_some() {
            crate::ui::states::loading_step(ui, "Searching tag values");
            return;
        }
        if let Some(results) = &app.disc.values {
            ui.text_disabled(format!("{} field matches", results.hits.len()));
            clipped_rows(ui, results.hits.len(), |i| {
                let h = &results.hits[i];
                chip(ui, &h.group);
                ui.same_line();
                if let Some(target) = &h.target {
                    if ui.small_button(format!("{} {}###target-{i}", icon::EYE, target.group)) {
                        open(actions, &h.map, target.tag, None);
                    }
                    ui.set_item_tooltip("Open the referenced tag.");
                    ui.same_line();
                }
                let val = h
                    .display
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(64)
                    .collect::<String>();
                if ui
                    .selectable_config(format!(
                        "{} · {} · {} = {val}###value-{i}",
                        h.name, h.map, h.field
                    ))
                    .build()
                {
                    open(actions, &h.map, h.tag, Some(h.field.clone()));
                }
            });
            if results.truncated {
                ui.text_disabled("More matches. Narrow the search.");
            }
            for problem in &results.problems {
                ui.text_wrapped(problem);
            }
            return;
        }
        let mut cache = app.disc_index.borrow_mut();
        let index = cache.index(app);
        let state = &app.disc;
        let refresh = self.results.as_ref().is_none_or(|r| {
            r.generation != index.generation
                || r.query != state.query
                || r.grouping != state.grouping
                || r.any != state.any
        });
        if refresh {
            let hits = index.search(&state.query, state.any);
            self.results = Some(Results {
                generation: index.generation,
                query: state.query.clone(),
                any: state.any,
                grouping: state.grouping,
                hits,
                groups: None,
                unreferenced: None,
            });
        }
        let r = self.results.as_mut().expect("search results refreshed");
        let expand = refresh && !r.query.is_empty() && r.hits.len() <= 100;
        let mut draw = |hits: &[usize]| rows(ui, app, view, index, hits, actions);
        for (name, recent) in [("Favourites", false), ("Recent", true)] {
            if let Some(_section) = ui.tree_node_config(name).span_avail_width(true).push() {
                let query = Query::parse(&r.query, r.any);
                let saved = app
                    .disc_saved_tags(recent, index)
                    .into_iter()
                    .filter_map(|(map, tag)| index.row_for(&map, tag.0))
                    .filter(|&i| {
                        let t = &index.rows[i];
                        query.score(&t.name, &t.path, &t.group, &t.map).is_some()
                    })
                    .collect::<Vec<_>>();
                if saved.is_empty() {
                    ui.text_disabled(if !r.query.is_empty() {
                        "No matches."
                    } else if recent {
                        "No tags opened yet."
                    } else {
                        "Pin a tag from its header."
                    });
                }
                draw(&saved);
            }
        }
        ui.separator();
        if !r.query.is_empty() && !r.hits.is_empty() {
            let _id = ui.push_id("disc-ranked");
            ui.text_disabled("Best matches");
            draw(&r.hits[..r.hits.len().min(8)]);
        }
        ui.text_disabled(format!("{} tags", r.hits.len()));
        if r.groups.is_none() {
            let progress = if r.grouping == Grouping::UsedBy {
                index.prepare_graphs(app, &r.hits)
            } else {
                Ok(None)
            };
            match progress {
                Ok(Some((done, total))) => scanning(ui, done, total),
                Err(why) => r.groups = Some(Err(why)),
                Ok(None) => {
                    r.groups = Some(index.groups(app, &r.hits, r.grouping).map(|mut groups| {
                        if r.query.trim().is_empty() {
                            for list in groups.values_mut() {
                                list.sort_by(|&a, &b| {
                                    let a = &index.rows[a];
                                    let b = &index.rows[b];
                                    (&a.name, &a.group, &a.map).cmp(&(&b.name, &b.group, &b.map))
                                });
                            }
                        }
                        if r.grouping == Grouping::Folders {
                            Groups::Folders(Folder::from_groups(groups))
                        } else {
                            Groups::Sections(groups)
                        }
                    }));
                }
            }
        }
        match &r.groups {
            Some(Ok(Groups::Folders(root))) => folders(ui, root, "", expand, &mut draw),
            Some(Ok(Groups::Sections(groups))) => {
                for (label, list) in groups {
                    let mut node = ui
                        .tree_node_config(format!("##{}-{label}", r.grouping.as_str()))
                        .label(format!("{label}  ({})", list.len()))
                        .span_avail_width(true);
                    if expand {
                        node = node.opened(true, Condition::Always);
                    }
                    if let Some(_section) = node.push() {
                        draw(list);
                    }
                }
            }
            Some(Err(why)) => crate::ui::states::failed(ui, "The tags could not be listed", why),
            None => {}
        }
        if !index.problems.is_empty()
            && ui.collapsing_header("Maps with errors", TreeNodeFlags::NONE)
        {
            for why in &index.problems {
                ui.text_wrapped(why);
            }
        }
        if ui.collapsing_header("Unreferenced tags", TreeNodeFlags::NONE) {
            let _id = ui.push_id("disc-unreferenced");
            ui.text_disabled("Tags with no known incoming references.");
            if r.unreferenced.is_none() {
                match index.prepare_graphs(app, &r.hits) {
                    Ok(Some((done, total))) => {
                        scanning(ui, done, total);
                        return;
                    }
                    Err(why) => r.unreferenced = Some(Err(why)),
                    Ok(None) => r.unreferenced = Some(index.unreferenced(app, &r.hits)),
                }
            }
            let results = r.unreferenced.as_ref().expect("scan finished");
            match results {
                Ok(hits) if hits.is_empty() => crate::ui::states::empty(ui, "No unreferenced tags"),
                Ok(hits) => draw(hits),
                Err(why) => {
                    crate::ui::states::failed(ui, "The unreferenced tags could not be found", why.as_str())
                }
            }
        }
    }

    pub(super) fn about(&mut self, ui: &Ui, app: &App, tag: TagId, actions: &mut Vec<Action>) {
        if !ui.collapsing_header("About this tag", TreeNodeFlags::NONE) {
            return;
        }
        let Some(map) = shown_map(app) else { return };
        let mut cache = app.disc_index.borrow_mut();
        let index = cache.index(app);
        let Some(row) = index.row_for(map, tag.0) else {
            return;
        };
        let t = &index.rows[row];
        ui.text_wrapped(format!("Map: {}", t.map));
        if t.path != t.name && crate::app::tag_api::path_leaf(&t.path).is_some() {
            ui.text_wrapped(format!("Path: {}", t.path));
        }
        if app.browsing().is_none()
            && let Some(issue) = super::inspector::issues(app).tag_row(tag)
        {
            ui.text_wrapped(&issue.text);
        }
        if self
            .links
            .as_ref()
            .is_none_or(|(g, n, _)| *g != index.generation || *n != row)
        {
            let links = match index.prepare_graphs(app, &[row]) {
                Ok(Some((done, total))) => {
                    scanning(ui, done, total);
                    return;
                }
                Err(why) => Err(why),
                Ok(None) => index.references(app, row),
            };
            self.links = Some((index.generation, row, links));
        }
        match &self.links.as_ref().unwrap().2 {
            Err(why) => crate::ui::states::failed(ui, "The references could not be read", why),
            Ok(links) => {
                if links.incomplete {
                    ui.text_disabled("Reference scan incomplete.");
                }
                for (label, refs, incoming) in [
                    ("Used by", &links.used_by, true),
                    ("Uses", &links.uses, false),
                ] {
                    if let Some(_section) = ui
                        .tree_node_config(label)
                        .label(format!("{label} ({})", refs.len()))
                        .default_open(true)
                        .push()
                    {
                        clipped_rows(ui, refs.len(), |i| {
                            let link = &refs[i];
                            let target = &index.rows[link.row];
                            chip(ui, &target.group);
                            ui.same_line();
                            if ui
                                .selectable_config(format!(
                                    "{} · {}###ref-{i}",
                                    target.name, link.field
                                ))
                                .build()
                            {
                                let field = if incoming {
                                    link.focus().map(str::to_owned)
                                } else {
                                    None
                                };
                                open(actions, &target.map, target.tag, field);
                            }
                        });
                    }
                }
            }
        }
    }
}
