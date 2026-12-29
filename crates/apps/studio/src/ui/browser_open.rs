//! Open from the browser's disc, remembered source or package store.
use dear_imgui_rs::Ui;
use super::kit::{self, dialog::{Dialog,PreviewPane}, field::Combo, icon::Icon, layout::{Len, Stick}, menu::MenuRow, row::Row, tips::Tip, tokens::size, words};
use super::{map_list::MapListUi, open_parts};
use crate::viewport::Gpu;
use crate::app::{Action,App};
use crate::web::start::{Ask, Listed};

#[derive(Default)]
pub(crate) struct Open {
    pub open: bool,
    kind: usize,
    query: String,
    side: Option<f32>,
}

enum Pick { Asset(String), File(Ask) }

impl MapListUi {
    /// Browser Home and Open use the same picture from the disc and the
    /// same GPU texture, including while its catalogue is still loading.
    pub(super) fn level_picture(&mut self, gpu: &mut Gpu<'_>, app: &App, level: &str) -> Option<kit::card::Shown> {
        let picture = app.campaign_level_picture("halo2", level).or_else(|| app.test_level_picture(level))?;
        let texture = self.picture(gpu, &format!("home-browser-{level}"), &picture)?;
        Some((texture, [picture.width, picture.height]))
    }
}

impl Open {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, pictures: &mut MapListUi, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let mut asked = None;
        Dialog::new("Open###studio-open").preview().show(ui,&mut self.open, |d| {
            let mut rows = Vec::new();
            let mut selected = 0;
            let mut preview = false;
            d.body(|| {
                let mut reset = d.search("here-search","Find a level, tag or package",&mut self.query);
                let picked = open_parts::filters(
                    ui, d.width(), self.kind,
                    &["Levels", "Tags in the level", "Local packages", "Remembered source"],
                    &[Len::Is(size::OPEN_GAME)],
                    |_, cell, _| {
                        let field = cell.stick(Stick::Left, [cell.width(), size::dialog_control()]);
                        field.draw(ui, |area| {
                            let tip = Tip::new("Browse", "Chooses a source on this device");
                            Combo::new("open-browse", tip, "Browse", area.width()).icon(Icon::Disc).list(ui, || {
                                for (id, label, request) in [
                                    ("disc", "Disc image", Ask::Disc), ("folder", "Folder", Ask::Folder),
                                    ("maps", "Map files", Ask::Files), ("package", "Package", Ask::Package),
                                ] {
                                    if MenuRow::new(id, label).does("Browses files on this device").show(ui) {
                                        asked = Some(request);
                                    }
                                }
                            });
                        });
                    },
                );
                if let Some(kind) = picked {
                    self.kind = kind;
                    reset = true;
                }
                if reset { d.select(0); }
                let query = self.query.to_lowercase();
                match self.kind {
                    0 => for Listed { map: m, title } in app.listed_maps() {
                            rows.push((title,m.kind.clone(),m.path.clone(),Icon::Level,Pick::File(Ask::Map(m.path.clone()))));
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
                let mut photo = |pick: &Pick| match pick {
                    Pick::File(Ask::Map(path)) => {
                        let stem = app.start.maps().find(|m| m.path == *path)?.stem().to_ascii_lowercase();
                        pictures.level_picture(gpu, app, &stem)
                    }
                    _ => None,
                };
                d.split_preview(["##open-list","open-divider","##open-detail"],&mut self.side,|pane,room| match pane {
                    PreviewPane::Choices => {
                        if rows.is_empty() { words::muted(ui,"No matches here. Choose another list or browse for a file."); }
                        open_parts::choices(ui, rows.len(), selected, room[1], reset, |i| {
                            let (title, note, detail, icon, pick) = &rows[i];
                            if d.pick(Row::new(&format!("open-{i}"),title).photo(photo(pick)).icon(*icon).note(note).does(detail),i == selected) { selected = i; }
                        });
                    }
                    PreviewPane::Detail => if let Some((title,note,detail,icon,pick)) = rows.get(selected) {
                        let shot = kit::card::Shot { id:"open-preview",tip:Tip::new(title,"Opens the selection"),note:"",picture:photo(pick),icon:*icon,off:None };
                        let description = (title != detail && note != detail).then_some(detail.as_str());
                        preview = open_parts::detail(ui, room[0], shot, note, description).clicked;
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
