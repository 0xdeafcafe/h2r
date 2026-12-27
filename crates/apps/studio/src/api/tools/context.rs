//! `context`: what is open, what the owner points at and what is not saved,
//! by the ids the other tools take.

use serde_json::{Value, json};
use studio_proto::method as m;

use super::super::tool_name;
use super::{Answer, Desk, RpcError, copy, cut_text, ids, notes};
use crate::app::shell::Doc;
use crate::app::string_drafts::DraftFilter;
use crate::app::{App, Selection, tag_api};

/// Tabs and selected things named one by one; the rest are counted.
const MOST_NAMED: usize = 12;

pub(super) fn call(desk: &mut Desk) -> Result<Answer, RpcError> {
    let window = desk.api.window;
    let works_in_a_copy = copy::copies_here(desk);
    let app = &mut *desk.app;
    if app.browsing().is_none() {
        // Tags of a level opened since: names for the ids below.
        let _ = super::super::tag_fields::sync_open_tags(app);
    }
    let level = app.loaded_map().map(str::to_owned);
    let selected = selected(app);
    let drafts = app.string_drafts.count(&DraftFilter::default());
    let mut data = json!({
        "level": level,
        "saves_to": level.as_ref().map(|_| format!("package:{}", app.patch_package(None))),
        "page": tool_name(app.tool),
        "in_front": app.front_doc().map(|doc| tab(app, doc)),
        "selected": selected.iter().take(MOST_NAMED).cloned().collect::<Vec<_>>(),
        "open_tags": open_tags(app),
        "unsaved": {"edits": app.unsaved_count(), "strings": drafts},
        "last_steps": app.edit_steps(true, 5).iter().map(|name| cut_text(name, 80)).collect::<Vec<_>>(),
        "window": window,
    });
    if selected.len() > MOST_NAMED {
        data["selected_in_all"] = json!(selected.len());
    }
    let kept = notes::rows(app, &app.patch_package(None));
    if !kept.is_empty() {
        data["notes"] = json!(kept);
    }
    if works_in_a_copy {
        data["works_in"] = json!("copy");
    }
    if let Some(map) = app.browsing() {
        // The Tags page shows another level's tags: ids are of those.
        data["tags_of"] = json!(map);
    }
    let says = match (&level, selected.len()) {
        (None, _) => "No level is open.".to_owned(),
        (Some(_), 0) => "A level is open and nothing in it is selected.".to_owned(),
        (Some(_), n) => format!("A level is open with {n} selected."),
    };
    let answer = Answer::new(says, data);
    Ok(match level {
        Some(_) => answer.next("find finds a thing by plain words; read reads one by its id."),
        None => {
            let levels = desk.app.maps().len();
            let next = if levels == 0 {
                "There are no levels to open: the owner has yet to choose their disc.".to_owned()
            } else {
                format!("find {{\"in\":\"levels\"}} answers the {levels} levels; call {} with {{\"map\":NAME}} opens one.", m::DOC_OPEN)
            };
            answer.next(next)
        }
    })
}

fn tab(app: &App, doc: Doc) -> Value {
    let id = match doc {
        Doc::Tag(tag) => ids::tag(app, tag),
        Doc::Map => "level".to_owned(),
        other => app.doc_id(other),
    };
    json!({"id": id, "title": cut_text(&app.doc_title(doc), 80), "unsaved": app.doc_dirty(doc)})
}

fn open_tags(app: &App) -> Vec<Value> {
    app.tabs().iter().filter(|t| matches!(t.doc, Doc::Tag(_))).take(MOST_NAMED).map(|t| tab(app, t.doc)).collect()
}

/// What is selected, what the owner picked last first.
fn selected(app: &App) -> Vec<Value> {
    let placed = |(kind, index)| {
        let label = app.session.scenario().map(|s| tag_api::placement_label(s, kind, index));
        json!({"id": ids::placed(kind, index), "label": label.map(|l| cut_text(&l, 80))})
    };
    match app.selection() {
        Some(Selection::Tag(id)) => vec![json!({"id": ids::tag(app, id)})],
        Some(Selection::Placement(kind, index)) => {
            let rest = app.session.selection().into_iter().filter(|&at| at != (kind, index));
            std::iter::once((kind, index)).chain(rest).map(placed).collect()
        }
        None => app.session.selection().into_iter().map(placed).collect(),
    }
}
