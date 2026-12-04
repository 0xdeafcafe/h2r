//! The inspector's About this tag section: the map, path, references and
//! referrers of the open tag.
use dear_imgui_rs::Ui;
use map::TagId;

use crate::app::disc::DiscAction;
use crate::app::disc_search::Relations;
use crate::app::{Action, App};
use crate::theme;

use super::clipped_rows;

fn shown_map(app: &App) -> Option<&str> {
    app.shown_map_name()
}

#[derive(Default)]
pub(super) struct Browser {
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

impl Browser {
    pub(super) fn about(&mut self, ui: &Ui, app: &App, tag: TagId, actions: &mut Vec<Action>) {
        if !theme::fold(ui, "About this tag", false) {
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
        if let Some(e) = app.shown_tags().tag(tag) {
            ui.text_wrapped(format!("Size: {} bytes", e.size));
        }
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
