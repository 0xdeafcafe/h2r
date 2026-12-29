//! `guide.*`: the guide's pages, Try it and the Practice package
//! (docs/apps/studio/design/guide.md; `app/guide.rs`, `app/practice.rs`).

use host_shell::words::say;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::shell::run;
use super::{P, Reply, err};
use crate::app::guide::{self, KEYS, Line, START, Shelf, Topic};
use crate::app::practice::{PRACTICE, PracticeAct};
use crate::app::{Action, App};

pub(super) fn call(app: &mut App, method: &str, p: &P<'_>) -> Reply {
    match method {
        m::GUIDE_READ => match p.opt_str("page")? {
            None => Ok(json!({"pages": pages()})),
            Some(id) => read(app, id),
        },
        m::GUIDE_TRY => {
            let id = p.str("id")?;
            // The topic by its own id, or by its page's: `sound` or `make-sound`.
            let topic = guide::topic(id).or_else(|| guide::topic_of(id)).ok_or_else(|| {
                let all: Vec<&str> = guide::TOPICS.iter().map(|t| t.id).collect();
                err(code::INVALID_PARAMS, format!("id {id:?}: one of {}", all.join(", ")))
            })?;
            if let Some(why) = app.try_off(topic) {
                return Err(err(code::REFUSED, why));
            }
            let log = run(app, Action::TryIt { id: topic.id.to_owned(), landed: false }, false)?;
            Ok(json!({"trying": topic.name, "saves_to": app.patch_package(None), "log": log}))
        }
        m::GUIDE_PRACTICE => {
            if let Some(act) = p.opt_str("act")? {
                let act =
                    PracticeAct::ALL.into_iter().find(|a| a.id() == act).ok_or_else(|| err(code::INVALID_PARAMS, format!("act {act:?}: again, throw, leave or back")))?;
                app.practice_do(act).map_err(|why| err(code::REFUSED, why))?;
            }
            let now = app.practice();
            Ok(json!({"package": PRACTICE, "things": now.things, "saves": now.saves, "before": app.practice_before(), "put_back": now.before}))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn pages() -> Vec<Value> {
    let folders = [Shelf::Alone, Shelf::Make, Shelf::Editors, Shelf::Keeping];
    folders.into_iter().flat_map(|on| guide::pages(on).into_iter().map(move |id| json!({"id": id, "title": guide::title(id), "folder": on.title()}))).collect()
}

fn read(app: &App, id: &str) -> Reply {
    let id = guide::known(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("the guide has no page {id:?}: guide.read lists them")))?;
    let tries = guide::topic_of(id).map(|topic| tries(app, topic));
    if let Some(text) = guide::read(id) {
        let sections: Vec<Value> = text.sections.iter().map(|s| json!({"title": say(s.title), "lines": s.lines.iter().map(words).collect::<Vec<_>>()})).collect();
        let opens: Vec<_> = text.opens.iter().map(|at| say(at)).collect();
        let next: Vec<&str> = text.next.iter().map(|(id, _)| *id).collect();
        return Ok(json!({"id": id, "title": text.title, "lead": say(text.lead), "opens": opens, "sections": sections, "next": next, "tries": tries}));
    }
    let lead = match id {
        START => "The first steps, and what can be made",
        KEYS => "Every key, and where it works",
        _ => guide::topic_of(id).map_or("", |t| t.lead),
    };
    Ok(json!({"id": id, "title": guide::title(id), "lead": say(lead), "tries": tries}))
}

fn tries(app: &App, topic: &Topic) -> Value {
    json!({"id": topic.id, "steps": topic.steps.map(say), "level": topic.level, "needs": topic.needs, "off": app.try_off(topic)})
}

fn words(line: &Line) -> String {
    match line {
        Line::Words(said) | Line::Point(said) => say(said).into_owned(),
        Line::Named { name, about } | Line::Step { name, about } => say(&format!("*{name}*: {about}")).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;

    fn call(app: &mut App, method: &str, params: Value) -> Reply {
        Api::new().call(app, method, params)
    }

    #[test]
    fn the_pages_are_listed_and_one_is_read() {
        let mut app = App::new();
        let list = call(&mut app, m::GUIDE_READ, json!({})).unwrap();
        let sound = list["pages"].as_array().unwrap().iter().find(|p| p["id"] == "sound").unwrap().clone();
        assert_eq!(sound, json!({"id": "sound", "title": "Sound", "folder": "The editors"}));
        let page = call(&mut app, m::GUIDE_READ, json!({"page": "sound"})).unwrap();
        assert!(page["sections"][1]["lines"][0].as_str().unwrap().starts_with("*Bring in a sound*"));
        let make = call(&mut app, m::GUIDE_READ, json!({"page": "make-sound"})).unwrap();
        assert_eq!((&make["tries"]["id"], &make["tries"]["level"]), (&json!("sound"), &json!("zanzibar")));
        assert_eq!(call(&mut app, m::GUIDE_READ, json!({"page": "nothing"})).unwrap_err().code, code::INVALID_PARAMS);
    }

    #[test]
    fn a_try_with_no_disc_says_so_and_makes_nothing() {
        let t = crate::app::map_cards_tests::Temp::new("guide-api");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let why = call(&mut app, m::GUIDE_TRY, json!({"id": "sound"})).unwrap_err();
        assert!(why.code == code::REFUSED && why.message.contains("disc"), "{}", why.message);
        // Its page's id names it too.
        assert_eq!(call(&mut app, m::GUIDE_TRY, json!({"id": "make-sound"})).unwrap_err().message, why.message);
        assert!(call(&mut app, m::GUIDE_PRACTICE, json!({})).unwrap()["things"].is_null());
        assert_eq!(call(&mut app, m::GUIDE_TRY, json!({"id": "nothing"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(call(&mut app, m::GUIDE_PRACTICE, json!({"act": "burn"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(call(&mut app, m::GUIDE_PRACTICE, json!({"act": "again"})).unwrap_err().code, code::REFUSED);
    }
}
