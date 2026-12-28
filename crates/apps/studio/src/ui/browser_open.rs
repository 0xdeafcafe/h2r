//! Open from the browser's disc, remembered source or package store.
use dear_imgui_rs::Ui;
use super::kit::{self, dialog::{Dialog,PreviewPane}, field::Combo, icon::Icon, menu::MenuRow, row::Row, tips::Tip, tokens::{size, space}, words};
use super::kit::layout::{Len, across};
use crate::app::{Action,App};
use crate::web::start::Ask;

#[derive(Default)]
pub(crate) struct Open {
    pub open: bool,
    kind: usize,
    query: String,
    side: Option<f32>,
}

enum Pick { Asset(String), File(Ask) }

impl Open {
    pub(super) fn draw(&mut self, ui:&Ui, app:&mut App, actions:&mut Vec<Action>) {
        let mut asked = None;
        Dialog::new("Open###studio-open").preview().show(ui,&mut self.open, |d| {
            let mut rows = Vec::new();
            let mut selected = 0;
            let mut preview = false;
            d.body(|| {
                if d.search("here-search","Find a level, tag or package",&mut self.query) { d.select(0); }
                if open_tools(ui, d.width(), &mut self.kind, &mut asked) { d.select(0); }
                let query = self.query.to_lowercase();
                match self.kind {
                    0 => if let Some(disc) = &app.start.disc {
                        for m in &disc.maps {
                            rows.push((m.name.clone(),m.kind.clone(),m.path.clone(),Icon::Level,Pick::File(Ask::Map(m.path.clone()))));
                        }
                    },
                    1 => for t in app.shown_tags().tags() {
                        if !query.is_empty() && !t.name.to_lowercase().contains(&query) && !t.group_label().contains(&query) { continue; }
                        rows.push((t.name.rsplit(['\\','/']).next().unwrap_or(&t.name).replace('_'," "),
                            crate::fields::row::kind_words(app.shown_tags(),t.group),t.name.clone(),kit::icon::tag(t.group),
                            Pick::Asset(format!("tag:{}:{}",tags::defs::fourcc_text(t.group),t.name))));
                    },
                    2 => {
                        let summaries = app.package_summaries();
                        for (id,name) in app.local_packages() {
                            let (name, detail) = summaries.iter().find(|p| p.id == id)
                                .map_or_else(|| (name, id.clone()), |p| (p.name.clone(), p.line()));
                            rows.push((name,"Local".into(),detail,Icon::Package,Pick::Asset(format!("package:{id}"))));
                        }
                    },
                    _ => if let Some(name) = &app.start.remembered {
                        rows.push((name.clone(),"Disc or folder".into(),"Continue with the last source".into(),Icon::Disc,Pick::File(Ask::Last)));
                    }
                }
                if self.kind != 1 && !query.is_empty() {
                    rows.retain(|(title,kind,detail,_,pick)| {
                        [title,kind,detail].iter().any(|s|s.to_lowercase().contains(&query))
                            || matches!(pick, Pick::Asset(id) if id.to_lowercase().contains(&query))
                    });
                }
                selected = d.selection(rows.len());
                let (one, many) = [("level","levels"), ("tag","tags"), ("package","packages"), ("recent source","recent sources")][self.kind];
                d.note(crate::app::frame::plural(rows.len(), one, many));
                d.split_preview(["##open-list","open-divider","##open-detail"],&mut self.side,|pane,room| match pane {
                    PreviewPane::Choices => {
                        if rows.is_empty() { words::muted(ui,"No matches here. Choose another list or browse for a file."); }
                        for (i,(title,note,detail,icon,_)) in rows.iter().enumerate() {
                            if d.pick(Row::new(&format!("open-{i}"),title).icon(*icon).note(note).does(detail),i == selected) { selected = i; }
                        }
                    }
                    PreviewPane::Detail => if let Some((title,note,detail,icon,_)) = rows.get(selected) {
                        let shot = kit::card::Shot { id:"open-preview",tip:Tip::new(title,"Opens the selection"),note:"",picture:None,icon:*icon,off:None };
                        preview = shot.alone(ui,[room[0],room[0]*9.0/16.0]).clicked;
                        {
                            let _title = words::push_bold(ui);
                            words::body(ui,words::fit_middle(ui, title, room[0]));
                        }
                        words::muted(ui,words::fit_middle(ui, note, room[0]));
                        if title != detail && note != detail { words::wrapped(ui,detail); }
                    }
                });
                d.select(selected);
            });
            let answer = d.action("open-selection","Open",false,rows.is_empty().then_some("Choose a row first"));
            if (answer == Some(true) || preview) && selected < rows.len() {
                match rows.swap_remove(selected).4 {
                    Pick::Asset(asset) => actions.push(Action::OpenAsset { asset,map:None }),
                    Pick::File(ask) => asked = Some(ask),
                }
            }
            answer.is_some() || preview || asked.is_some()
        });
        if let Some(ask) = asked { app.start.ask(ask); }
    }
}

fn open_tools(ui: &Ui, width: f32, kind: &mut usize, asked: &mut Option<Ask>) -> bool {
    let kinds = ["Levels", "Tags", "Packages", "Recent"];
    let tips = ["Levels on the disc", "Tags in the level", "Local packages", "Remembered source"];
    let browse = Len::Part { share: 0.5, least: 0.0, most: size::LEVEL_CARD };
    let mut changed = false;
    kit::layout::column_wide(ui, width, |column| {
        column.put(|width| {
            across(ui, [width, size::TOOL], &[Len::REST, browse], space::edge(), |n, cell| {
                if n == 0 {
                    if let Some(i) = kit::tabs::choice(ui, "Show", &kinds, &tips, "open-kinds", *kind, cell.width()) {
                        *kind = i;
                        changed = true;
                    }
                } else {
                    browse_sources(ui, cell.width(), asked);
                }
            });
        });
        column.space(space::edge());
    });
    changed
}

fn browse_sources(ui: &Ui, width: f32, asked: &mut Option<Ask>) {
    let tip = Tip::new("Browse", "Chooses a source on this device");
    Combo::new("open-browse", tip, "Browse", width).icon(Icon::Disc).list(ui, || {
        for (id, label, ask) in [
            ("disc", "Disc image", Ask::Disc),
            ("folder", "Folder", Ask::Folder),
            ("maps", "Map files", Ask::Files),
            ("package", "Package", Ask::Package),
        ] {
            if MenuRow::new(id, label).does("Browses files on this device").show(ui) {
                *asked = Some(ask);
            }
        }
    });
}
