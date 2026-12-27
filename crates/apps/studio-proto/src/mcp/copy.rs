//! The copy an assistant works in when the owner has it so
//! (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own"). The
//! owner's Studio refuses an edit of the open level and says why; this makes
//! the copy, asks there instead, and carries what was made back when it is
//! offered. Studio itself does everything: this only knows whom to ask.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};

use super::{Failure, Link, Told};
use crate::{method, tools};

/// Opens a copy, as `copy.start` answered it, in a Studio of its own.
pub(super) type Opens = dyn Fn(&Value) -> Result<Arc<dyn Link>, String> + Send + Sync;

/// The most edits named when an assistant has to make them again.
const NAMED: usize = 20;

/// Which Studio answers a tool: the owner's, or the copy's.
pub(super) struct Desk {
    pub(super) owner: Arc<dyn Link>,
    opens: Box<Opens>,
    held: Mutex<Option<Held>>,
}

/// The copy there is.
#[derive(Clone)]
struct Held {
    id: String,
    studio: Arc<dyn Link>,
    /// The edits the owner was offered last.
    offered: Vec<Value>,
}

/// What an answer says past what Studio answered.
#[derive(Default)]
struct Aside(Vec<String>);

impl Aside {
    fn onto(self, mut said: Value) -> Value {
        if !self.0.is_empty() {
            let text = said["text"].as_str().unwrap_or_default();
            said["text"] = json!(format!("{}\n{text}", self.0.join("\n")));
        }
        said
    }
}

/// Whether the owner's Studio answers `asked` whatever the assistant works
/// in: what the owner has open, and what is between the two of them.
fn is_owners(asked: &Value) -> bool {
    let given = &asked["arguments"];
    match asked["name"].as_str().unwrap_or_default() {
        "context" => true,
        "picture" => given["of"] == "window",
        "call" => given["method"].as_str().is_some_and(tools::is_owners),
        "read" => is_note(&given["id"]),
        "change" => given["edits"].as_array().is_some_and(|edits| !edits.is_empty() && edits.iter().all(|edit| is_note(&edit["id"]))),
        _ => false,
    }
}

/// Whether `id` is of the notes on the package: there is one set of them,
/// and it is in the owner's Studio.
fn is_note(id: &Value) -> bool {
    id.as_str().map(str::trim).is_some_and(|id| id == "notes" || id.starts_with("note:"))
}

fn is_offer(asked: &Value) -> bool {
    asked["name"] == "history" && asked["arguments"]["do"] == "offer"
}

/// What a set holds, edit by edit.
fn entries(made: &Value) -> Vec<Value> {
    made["set"]["entries"].as_array().cloned().unwrap_or_default()
}

/// One call's progress, told by more than one question.
fn shared(told: Option<Told>) -> impl Fn() -> Option<Told> {
    let told = told.map(|told| Arc::new(Mutex::new(told)));
    move || -> Option<Told> {
        let told = told.clone()?;
        Some(Box::new(move |doing: &str| {
            let mut told = told.lock().unwrap_or_else(|e| e.into_inner());
            (*told)(doing);
        }))
    }
}

impl Desk {
    pub(super) fn new(owner: Arc<dyn Link>, opens: Box<Opens>) -> Self {
        Desk { owner, opens, held: Mutex::new(None) }
    }

    /// Ends the copy, if there is one.
    pub(super) fn end(&self) {
        *self.held() = None;
    }

    fn held(&self) -> MutexGuard<'_, Option<Held>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs a tool: `asked` is what `tools.call` takes.
    pub(super) fn tool(&self, asked: Value, told: Option<Told>) -> Result<Value, Failure> {
        let told = shared(told);
        let mut aside = Aside::default();
        if is_offer(&asked) {
            return self.offer(asked, told());
        }
        if is_owners(&asked) {
            let mut said = self.owner.call(method::TOOLS_CALL, asked.clone(), told(), false)?;
            if asked["name"] == "context" {
                self.context(&mut said);
            }
            return Ok(said);
        }
        let held = self.current(&mut aside)?;
        if let Some(held) = held {
            return held.studio.call(method::TOOLS_CALL, asked, told(), false).map(|said| aside.onto(said));
        }
        let said = self.owner.call(method::TOOLS_CALL, asked.clone(), told(), false)?;
        if said["refused"]["why"] != tools::IN_A_COPY {
            return Ok(aside.onto(said));
        }
        match self.start(told(), &mut aside)? {
            Some(studio) => studio.call(method::TOOLS_CALL, asked, told(), false),
            // The owner turned it off between the two questions.
            None => self.owner.call(method::TOOLS_CALL, asked, told(), false),
        }
        .map(|said| aside.onto(said))
    }

    /// The copy to work in: none once the owner has decided on what it
    /// offered, for their level has moved on from it.
    fn current(&self, aside: &mut Aside) -> Result<Option<Held>, Failure> {
        let mut now = self.held();
        let Some(held) = now.clone() else { return Ok(None) };
        if held.offered.is_empty() {
            return Ok(Some(held));
        }
        let read = self.owner.call(method::COPY_READ, json!({"id": held.id}), None, false);
        let state = read.as_ref().ok().and_then(|set| set["state"].as_str()).unwrap_or_default();
        let word = match state {
            "accepted" => "accepted",
            "discarded" => "turned down",
            // Not decided, or the owner's Studio does not answer: the work
            // goes on where it is.
            _ => return Ok(Some(held)),
        };
        let made = held.studio.call(method::COPY_SET, json!({}), None, false).unwrap_or_default();
        let since: Vec<Value> = entries(&made).into_iter().filter(|entry| !held.offered.contains(entry)).map(|entry| entry["edit"].clone()).collect();
        *now = None;
        let mut says = format!("The owner has {word} the edits you offered, so that copy is done with, and what you see is from their level as it is.");
        if !since.is_empty() {
            let edits = json!(since.iter().take(NAMED).collect::<Vec<_>>()).to_string().replace('<', "\\u003c").replace('>', "\\u003e");
            says.push_str(&format!(" {} edits you made after you offered are in neither: make them again with change if they are still wanted.\n<studio-data>\n{edits}\n</studio-data>", since.len()));
        }
        aside.0.push(says);
        Ok(None)
    }

    /// Makes the copy, unless there is one already. `None`: the owner's
    /// Studio says to work in the open level after all.
    fn start(&self, told: Option<Told>, aside: &mut Aside) -> Result<Option<Arc<dyn Link>>, Failure> {
        // Two edits at once wait here, and the second finds the copy made.
        let mut now = self.held();
        if let Some(held) = &*now {
            return Ok(Some(held.studio.clone()));
        }
        let failed = |why: String| {
            Failure::Away(format!(
                "The owner has you work in a copy of their level, and it could not be made: {why}. Nothing was changed. Tell the owner: Tools > Settings has the switch that lets you work in the open level."
            ))
        };
        let mut told = told;
        let mut tell = |doing: &str| {
            if let Some(told) = &mut told {
                told(doing);
            }
        };
        tell("making a copy of the level to work in");
        let copy = self.owner.call(method::COPY_START, json!({}), None, false).map_err(|why| match why {
            Failure::Refused(_, words) | Failure::Away(words) => failed(words),
        })?;
        if copy["works_in"] != "copy" {
            return Ok(None);
        }
        tell("opening the copy");
        let studio = (self.opens)(&copy).map_err(failed)?;
        studio.call(method::COPY_OPEN, json!({"dir": copy["dir"]}), None, false).map_err(|why| match why {
            Failure::Refused(_, words) | Failure::Away(words) => failed(words),
        })?;
        let id = copy["id"].as_str().unwrap_or_default().to_owned();
        *now = Some(Held { id, studio: studio.clone(), offered: Vec::new() });
        aside.0.push("You work in a copy of the owner's level: nothing you do here reaches theirs until you offer it (history, do offer) and they accept.".into());
        Ok(Some(studio))
    }

    /// Puts what the copy has before the owner.
    fn offer(&self, mut asked: Value, told: Option<Told>) -> Result<Value, Failure> {
        let mut now = self.held();
        let mut offered = Vec::new();
        if let Some(held) = &*now {
            let made = held.studio.call(method::COPY_SET, json!({}), None, false)?;
            offered = entries(&made);
            asked["set"] = made["set"].clone();
        }
        let said = self.owner.call(method::TOOLS_CALL, asked, told, false)?;
        if let (Some(held), false) = (&mut *now, said["failed"] == true) {
            held.offered = offered;
        }
        Ok(said)
    }

    /// Says under what the owner has open that the work is elsewhere.
    fn context(&self, said: &mut Value) {
        let Some(held) = self.held().clone() else { return };
        let made = held.studio.call(method::COPY_SET, json!({}), None, false).unwrap_or_default();
        let (all, text) = (entries(&made), said["text"].as_str().unwrap_or_default());
        let says = match (all.is_empty(), all == held.offered) {
            (true, _) => "This is the owner's Studio. You work in a copy of their level, with no edits yet.".to_owned(),
            (_, true) => format!("This is the owner's Studio. You work in a copy of their level: your {} edits are before them and wait for their verdict (review.wait).", all.len()),
            _ => format!("This is the owner's Studio. You work in a copy of their level with {} edits, not all of them offered: history, do offer puts them before the owner.", all.len()),
        };
        said["text"] = json!(format!("{text}\n{says}"));
    }
}

/// The folder of a copy, gone when the work in it is.
pub(super) struct Folder(pub(super) PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // What stays behind the next copy deletes (`copy.start`).
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Asked = Mutex<Vec<(String, Value)>>;

    /// The owner's Studio with copies on. Its reviews are as `state` says.
    #[derive(Default)]
    struct Owners {
        asked: Asked,
        state: Mutex<&'static str>,
        live: Mutex<bool>,
    }

    /// A copy's Studio. Every `change` adds an edit to its set.
    #[derive(Default)]
    struct Copys {
        asked: Asked,
        made: Mutex<Vec<Value>>,
    }

    impl Link for Owners {
        fn call(&self, method: &str, params: Value, _: Option<Told>, _: bool) -> Result<Value, Failure> {
            self.asked.lock().unwrap().push((method.to_owned(), params.clone()));
            Ok(match method {
                method::COPY_START if *self.live.lock().unwrap() => json!({"works_in": "live", "why": "the owner has it so"}),
                method::COPY_START => json!({"works_in": "copy", "id": "a1", "dir": "/copies/a1"}),
                method::COPY_READ => json!({"state": *self.state.lock().unwrap()}),
                _ if params["name"] == "change" && !*self.live.lock().unwrap() => json!({"text": "No.", "failed": true, "refused": {"why": tools::IN_A_COPY}}),
                _ => json!({"text": "Theirs."}),
            })
        }
    }

    impl Link for Copys {
        fn call(&self, method: &str, params: Value, _: Option<Told>, _: bool) -> Result<Value, Failure> {
            self.asked.lock().unwrap().push((method.to_owned(), params.clone()));
            let mut made = self.made.lock().unwrap();
            if params["name"] == "change" {
                let n = made.len();
                made.push(json!({"edit": {"id": "vehicles[0]", "value": n}}));
            }
            Ok(match method {
                method::COPY_SET => json!({"edits": made.len(), "set": {"id": "a1", "entries": *made}}),
                _ => json!({"text": "The copy's."}),
            })
        }
    }

    fn two() -> (Arc<Owners>, Arc<Copys>, Desk) {
        let (owner, copy) = (Arc::new(Owners::default()), Arc::new(Copys::default()));
        *owner.state.lock().unwrap() = "pending";
        let opened = copy.clone();
        let desk = Desk::new(owner.clone(), Box::new(move |_| Ok(opened.clone())));
        (owner, copy, desk)
    }

    fn text(desk: &Desk, name: &str, arguments: Value) -> String {
        let said = desk.tool(json!({"name": name, "arguments": arguments}), None).unwrap();
        said["text"].as_str().unwrap().to_owned()
    }

    fn methods(asked: &Asked) -> Vec<String> {
        asked.lock().unwrap().iter().map(|(method, params)| format!("{method} {}", params["name"].as_str().unwrap_or_default()).trim().to_owned()).collect()
    }

    #[test]
    fn the_first_edit_makes_the_copy_and_all_after_it_is_asked_there() {
        let (owner, copy, desk) = two();
        // Reading makes none.
        assert_eq!(text(&desk, "read", json!({"id": "level"})), "Theirs.");
        let said = text(&desk, "change", json!({"edits": []}));
        assert!(said.contains("You work in a copy") && said.ends_with("The copy's."), "{said}");
        assert_eq!(methods(&copy.asked), ["copy.open", "tools.call change"]);
        assert_eq!(copy.asked.lock().unwrap()[0].1, json!({"dir": "/copies/a1"}));
        assert_eq!(text(&desk, "read", json!({"id": "level"})), "The copy's.");
        assert_eq!(text(&desk, "change", json!({"edits": []})), "The copy's.", "it is said once");
        assert_eq!(methods(&owner.asked), ["tools.call read", "tools.call change", "copy.start"]);
        // What the owner has open is still theirs to say.
        let said = text(&desk, "context", json!({}));
        assert!(said.starts_with("Theirs.") && said.contains("with 2 edits, not all of them offered"), "{said}");
        assert_eq!(text(&desk, "picture", json!({"of": "window"})), "Theirs.");
        assert_eq!(text(&desk, "picture", json!({"of": "level"})), "The copy's.");
        assert_eq!(text(&desk, "call", json!({"method": "review.wait"})), "Theirs.");
        assert_eq!(text(&desk, "call", json!({"method": "sky.set"})), "The copy's.");
        // There is one set of notes.
        assert_eq!(text(&desk, "read", json!({"id": "notes"})), "Theirs.");
    }

    #[test]
    fn an_offer_carries_the_set_and_a_decided_copy_is_done_with() {
        let (owner, copy, desk) = two();
        text(&desk, "change", json!({}));
        assert_eq!(text(&desk, "history", json!({"do": "offer", "label": "one"})), "Theirs.");
        let (_, sent) = owner.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((&sent["set"]["id"], sent["set"]["entries"].as_array().unwrap().len()), (&json!("a1"), 1));
        assert!(text(&desk, "context", json!({})).contains("wait for their verdict"));

        // It can go on while the owner looks.
        assert_eq!(text(&desk, "change", json!({})), "The copy's.");
        *owner.state.lock().unwrap() = "accepted";
        let said = text(&desk, "read", json!({"id": "level"}));
        assert!(said.contains("has accepted") && said.contains("1 edits you made after") && said.ends_with("Theirs."), "{said}");
        assert!(said.contains(r#"{"id":"vehicles[0]","value":1}"#), "{said}");
        // The next edit is in a new copy.
        text(&desk, "change", json!({}));
        assert_eq!(methods(&owner.asked).iter().filter(|m| *m == "copy.start").count(), 2);
        assert_eq!(methods(&copy.asked).iter().filter(|m| *m == "copy.open").count(), 2);
    }

    #[test]
    fn with_copies_off_every_edit_is_the_open_levels() {
        let (owner, copy, desk) = two();
        *owner.live.lock().unwrap() = true;
        assert_eq!(text(&desk, "change", json!({})), "Theirs.");
        assert_eq!(text(&desk, "history", json!({"do": "offer"})), "Theirs.", "Studio says there is nothing to offer");
        assert!(copy.asked.lock().unwrap().is_empty());
        assert_eq!(methods(&owner.asked), ["tools.call change", "tools.call history"]);
    }

    #[test]
    fn a_copy_that_cannot_be_made_is_said_and_the_level_is_left_alone() {
        let owner = Arc::new(Owners::default());
        let desk = Desk::new(owner.clone(), Box::new(|_| Err("no room".into())));
        match desk.tool(json!({"name": "change", "arguments": {}}), None) {
            Err(Failure::Away(words)) => assert!(words.contains("no room") && words.contains("Nothing was changed"), "{words}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(methods(&owner.asked), ["tools.call change", "copy.start"]);
    }
}
