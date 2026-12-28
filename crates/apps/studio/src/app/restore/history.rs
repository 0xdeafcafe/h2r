use serde_json::{Value, json};

use crate::app::App;
use crate::app::past::{Filter, Kind, Way, Who};

pub(super) fn save(app: &App) -> Value {
    let page = &app.past.page;
    let thing = app
        .past
        .front()
        .and_then(|(_, detail)| detail?.things.get(page.thing))
        .map(|thing| &thing.id);
    json!({
        "version": 1,
        "entry": page.picked,
        "thing": thing,
        "then": page.then,
        "way": match page.way { Way::Line => "line", Way::Beside => "beside", Way::Blink => "blink" },
        "no_ghosts": page.no_ghosts,
        "filter": {
            "find": page.filter.find,
            "what": page.filter.what.map(Kind::words),
            "who": page.filter.who.map(Who::words),
            "package": page.filter.package
        }
    })
}

/// The book and its detail can land on different frames. None means one
/// of the two reads is still underway.
pub(super) fn restore(app: &mut App, record: &Value) -> Option<Result<Value, String>> {
    if record["version"].as_u64() != Some(1) {
        return Some(Err("unknown History record version".into()));
    }
    let entry = record["entry"].as_str();
    if let Some(key) = entry {
        app.past_follow();
        let book = app.past.book.as_ref()?;
        match book.entry(key) {
            None if book.more => return None,
            None => {
                filters(app, record);
                return Some(Err(format!("History entry {key} no longer exists")));
            }
            Some(_) => {}
        }
        app.past.page.picked = Some(key.into());
        app.past.page.thing = 0;
        app.past.page.then = (record["then"].as_str() == Some(key)
            && app
                .past
                .book
                .as_ref()
                .and_then(|book| book.entry(key))
                .is_some_and(|entry| entry.looks_back()))
        .then(|| key.to_owned());
        if let Some(id) = record["thing"].as_str() {
            app.inline(|app| app.past_detail(key));
            let at = app
                .past
                .front()
                .and_then(|(_, detail)| detail?.things.iter().position(|thing| thing.id == id));
            if let Some(at) = at {
                app.past.page.thing = at;
            } else {
                app.notice(format!("Restart: History detail {id} no longer exists"));
            }
        }
    }
    filters(app, record);
    Some(Ok(save(app)))
}

fn filters(app: &mut App, record: &Value) {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let filter = &record["filter"];
    app.past.page.filter = Filter {
        find: text(&filter["find"]).unwrap_or_default(),
        what: Kind::ALL
            .into_iter()
            .find(|k| filter["what"].as_str() == Some(k.words())),
        who: Who::ALL
            .into_iter()
            .find(|w| filter["who"].as_str() == Some(w.words())),
        package: text(&filter["package"]),
        ..Filter::default()
    };
    app.past.page.no_ghosts = record["no_ghosts"].as_bool().unwrap_or_default();
    app.past.page.way = match record["way"].as_str() {
        Some("beside") => Way::Beside,
        Some("blink") => Way::Blink,
        _ => Way::Line,
    };
}
