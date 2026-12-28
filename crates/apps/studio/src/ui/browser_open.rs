//! Open from the browser's disc, remembered source or package store.
use dear_imgui_rs::Ui;
use super::kit::{self, button::Button, dialog::{Dialog,PreviewPane}, icon::Icon, row::Row, words};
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
        let kinds = ["Levels","Tags","Packages","Recent"];
        let mut asked = None;
        Dialog::new("Open###studio-open").preview().show(ui,&mut self.open, |d| {
            let mut rows = Vec::new();
            let mut selected = 0;
            d.body(|| {
                if d.search("here-search","Find a level, tag or package",&mut self.query) { d.select(0); }
                if let Some(i) = kit::tabs::segmented_tips(ui,&kinds,&["Levels on the disc","Tags in the level","Local packages","Remembered source"],"open-kinds",self.kind) {
                    self.kind = i;
                    d.select(0);
                }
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
                    2 => for (id,name) in app.local_packages() {
                        rows.push((name,"Local".into(),id.clone(),Icon::Package,Pick::Asset(format!("package:{id}"))));
                    },
                    _ => if let Some(name) = &app.start.remembered {
                        rows.push((name.clone(),"Disc or folder".into(),"Continue with the last source".into(),Icon::Disc,Pick::File(Ask::Last)));
                    }
                }
                if self.kind != 1 && !query.is_empty() {
                    rows.retain(|(title,kind,detail,..)| [title,kind,detail].iter().any(|s|s.to_lowercase().contains(&query)));
                }
                selected = d.selection(rows.len());
                d.split_preview(["##open-list","open-divider","##open-detail"],&mut self.side,|pane,_| match pane {
                    PreviewPane::Choices => {
                        if rows.is_empty() { words::muted(ui,"No matches here. Choose another list or browse for a file."); }
                        for (i,(title,note,detail,icon,_)) in rows.iter().enumerate() {
                            if d.pick(Row::new(&format!("open-{i}"),title).icon(*icon).note(note).does(detail),i == selected) { selected = i; }
                        }
                    }
                    PreviewPane::Detail => if let Some((title,note,detail,..)) = rows.get(selected) {
                        words::section(ui,title);
                        words::muted(ui,note);
                        words::wrapped(ui,detail);
                    }
                });
                d.select(selected);
                kit::bar::action_group(ui,|row| {
                    for (id,label,ask) in [("disc","Disc image",Ask::Disc),("folder","Folder",Ask::Folder),("maps","Map files",Ask::Files),("package","Package",Ask::Package)] {
                        if row.show(Button::new(id,label,"Browses files on this device")) { asked = Some(ask); }
                    }
                });
            });
            let answer = d.action("open-selection","Open",false,rows.is_empty().then_some("Choose a row first"));
            if answer == Some(true) && selected < rows.len() {
                match rows.swap_remove(selected).4 {
                    Pick::Asset(asset) => actions.push(Action::OpenAsset { asset,map:None }),
                    Pick::File(ask) => asked = Some(ask),
                }
            }
            answer.is_some() || asked.is_some()
        });
        if let Some(ask) = asked { app.start.ask(ask); }
    }
}
