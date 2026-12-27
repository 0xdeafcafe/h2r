//! How the screens link together (docs/apps/studio/design/menu-flow.md):
//! `flow.graph`, `flow.path`, `flow.check`, `flow.link` and `flow.open`, over
//! [`crate::app::ui_flow`]. A link is set in the file that holds it as the
//! window sets it, with the same undo.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;
use crate::app::ui_flow::check::{self, Wrong};
use crate::app::ui_flow::{Graph, named_new, paths};
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, Pick};

/// The provider.
#[derive(Default)]
pub struct UiFlow;

/// The ways `flow.path` answers when it is not told how many, and the most.
const WAYS: usize = 20;
const MOST: usize = 200;

const METHODS: &[MethodDef] = &[
    def(
        m::FLOW_GRAPH,
        "Every screen and every link between them, the game's and ours: `screens` with an id (game:6 for the game's screen 6, a place such as place:boot, or our screen's name), and `links` with the button, where it goes (goes: screen, back, stays, unread or missing) and how that is known (how: code with the address, tag, rust with the file and its line in the note, file for the screen's own file, guess with why). `fixed` says why a link can't be set; null means flow.link can. `was` is where the game sends a button of its own that the package edits go to sends elsewhere. `share` counts them. `area` keeps one area's screens and the links that touch them",
        r#"{"area?":"string"}"#,
        r#"{"screens":"[{id,name,kind,area,tag,goes_back}]","links":"[{from,button,press,words,to,goes,how,at,note,fixed,was}]","areas":"[{id,name}]","share":"{links,code,tag,rust,file,guess,unread,editable}"}"#,
        r#"{"area":"menu"}"#,
    ),
    def(
        m::FLOW_PATH,
        "Every way from one screen to another, each screen once on a way, the shortest first. A screen is its id, or its tag's name for one of the game's. A step says the button and its words; `back` is B to the screen that opened it. `more` says that there are more than `most` (20), or that the search was stopped",
        r#"{"from":"string","to":"string","most?":"integer"}"#,
        r#"{"ways":"[[{from,button,words,to,how,back}]]","more":"boolean"}"#,
        r#"{"from":"game:6","to":"game:12"}"#,
    ),
    def(
        m::FLOW_CHECK,
        "What is wrong with the links: `missing` (goes to a screen there is none of), `unreached` (nothing opens it from the start of the game or any moment of it), `no-way-back` (B does nothing and no button leaves it), `unread` (nobody has read where the press goes)",
        "{}",
        r#"{"findings":"[{what,screen,button,text}]","counts":"{missing,unreached,no-way-back,unread}","share":"object"}"#,
        "{}",
    ),
    def(
        m::FLOW_LINK,
        "Send a button to another screen, as one undo step (ui.undo; ui.save writes it): `from` the screen it is on, ours or the game's (game:186), `button` its id (waves, coop:guest for what it opens under a condition, row.1, action.0), `to` a screen of ours, or `new` for a screen made for it, by its title. It is kept in the screen's file, or in content/ui/links.yaml for a screen with none, which `unsaved` calls links. A few buttons of the game's own menus (game:6 row.2) go elsewhere while a package is on: they are kept in the links.yaml of the package edits go to, which `unsaved` calls game-links, may go to game:19, game:193 and game:60 too, and go back where the game sends them with `to` as their `was`. REFUSED with the reason: a link that only the game's code or our Rust holds, a screen the game can't open from there, and a new one, which the game has no code for, except from the samples and from other new ones",
        r#"{"from":"string","button":"string","to?":"string","new?":"string"}"#,
        r#"{"link":"object","was":"string|null","unsaved":"[string]"}"#,
        r#"{"from":"forge.menu","button":"waves","to":"forge.settings"}"#,
    ),
    def(
        m::FLOW_OPEN,
        "Open a screen on the main menu of the game that runs, with its file as it is edited here (the game's ui.reload, then its ui.open), to try a link at once: `screen` its id in flow.graph. Without `screen`, how far the last one is. `state` is none, asked, open or refused, with `why`: the game answers a few frames later. REFUSED with the reason: no game, a game in a level, and a screen that needs what the press before it gets ready",
        r#"{"screen?":"string"}"#,
        r#"{"screen":"string|null","state":"string","why":"string|null"}"#,
        "{}",
    ),
];

impl Provider for UiFlow {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::FLOW_GRAPH => Some(graph(app, &p)),
            m::FLOW_PATH => Some(path(app, &p)),
            m::FLOW_CHECK => Some(Ok(checked(app))),
            m::FLOW_LINK => Some(link(app, &p)),
            m::FLOW_OPEN => Some(open(app, &p)),
            _ => None,
        }
    }
}

/// The screen an id or a tag's name is of.
fn screen(graph: &Graph, id: &str) -> Result<usize, RpcError> {
    graph.at(id).or_else(|| graph.screens.iter().position(|s| s.tag.as_deref() == Some(id))).ok_or_else(|| err(code::INVALID_PARAMS, format!("no screen {id:?} (flow.graph lists them)")))
}

fn graph(app: &mut App, p: &P) -> Reply {
    let graph = app.ui_flow();
    let mut whole = graph.json();
    let Some(area) = p.opt_str("area")? else { return Ok(whole) };
    if !crate::app::ui_flow::AREAS.iter().any(|(id, _)| *id == area) {
        return Err(err(code::INVALID_PARAMS, format!("no area {area:?} (flow.graph lists them)")));
    }
    let mut kept = std::collections::BTreeSet::new();
    let mut keep = |key: &str, test: &mut dyn FnMut(&Value) -> bool| {
        if let Some(list) = whole[key].as_array_mut() {
            list.retain(|v| test(v));
        }
    };
    keep("screens", &mut |s| {
        let here = s["area"] == area;
        if here {
            kept.insert(s["id"].as_str().unwrap_or_default().to_owned());
        }
        here
    });
    keep("links", &mut |l| ["from", "to"].iter().any(|end| l[*end].as_str().is_some_and(|id| kept.contains(id))));
    Ok(whole)
}

fn path(app: &mut App, p: &P) -> Reply {
    let graph = app.ui_flow();
    let (from, to) = (screen(&graph, p.str("from")?)?, screen(&graph, p.str("to")?)?);
    let most = p.get("most").and_then(Value::as_u64).map_or(WAYS, |n| (n as usize).clamp(1, MOST));
    let found = paths::between(&graph, from, to, most);
    let ways: Vec<Value> = found
        .ways
        .iter()
        .map(|way| {
            way.iter()
                .map(|step| {
                    let link = step.link.map(|n| &graph.links[n]);
                    json!({
                        "from": graph.screens[step.from].id,
                        "button": link.map_or("B", |l| l.port()),
                        "words": link.map_or("Back", |l| l.words.as_str()),
                        "to": graph.screens[step.to].id,
                        "how": link.map(|l| l.how),
                        "back": link.is_none(),
                    })
                })
                .collect()
        })
        .collect();
    Ok(json!({ "ways": ways, "more": found.more }))
}

fn checked(app: &mut App) -> Value {
    let graph = app.ui_flow();
    let found = check::check(&graph);
    let counts: serde_json::Map<String, Value> = Wrong::ALL
        .iter()
        .map(|what| {
            let name = json!(what).as_str().unwrap_or_default().to_owned();
            (name, json!(found.iter().filter(|f| f.what == *what).count()))
        })
        .collect();
    let findings: Vec<Value> = found.iter().map(|f| json!({ "what": f.what, "screen": graph.screens[f.screen].id, "button": f.link.map(|n| graph.links[n].port()), "text": f.text })).collect();
    json!({ "findings": findings, "counts": counts, "share": graph.share() })
}

fn open(app: &mut App, p: &P) -> Reply {
    if let Some(id) = p.opt_str("screen")? {
        let graph = app.ui_flow();
        let id = graph.screens[screen(&graph, id)?].id.clone();
        app.flow_open(&id).map_err(|why| err(code::REFUSED, why))?;
    }
    Ok(app.ui_screens.in_game.json())
}

fn link(app: &mut App, p: &P) -> Reply {
    let (from, button) = (p.str("from")?.to_owned(), p.str("button")?.to_owned());
    let (to, new) = (p.opt_str("to")?.map(str::to_owned), p.opt_str("new")?.map(str::to_owned));
    let before = app.ui_flow();
    let at = screen(&before, &from)?;
    let from = before.screens[at].id.clone();
    let held = |graph: &Graph| graph.out(at).find(|(_, l)| l.port() == button).map(|(_, l)| l.clone());
    let link = held(&before).ok_or_else(|| err(code::INVALID_PARAMS, format!("{from} has no button {button:?} (flow.graph lists them)")))?;
    if let Some(why) = link.fixed() {
        return Err(err(code::REFUSED, why));
    }
    let was = before.link_json(&link)["to"].clone();
    // Undo takes back what was done to the screen shown.
    if let Some(state) = app.ui_screens.all().into_iter().find(|(n, _)| *n == from).and_then(|(_, s)| s.into_iter().next()) {
        app.dispatch(Action::UiPick(Pick::Native { screen: from.clone(), state }));
    }
    let edit = match (to, new) {
        (Some(to), None) => {
            let to = before.at(&to).map_or(to, |n| before.screens[n].id.clone());
            EditAction::SetOpen { screen: from.clone(), id: button.clone(), to }
        }
        (None, Some(title)) => EditAction::NewScreen { name: named_new(&from, &title), title, from: Some((from.clone(), button.clone())) },
        _ => return Err(err(code::INVALID_PARAMS, "to: the screen it is to open, or new: the title of one to make, one of the two")),
    };
    app.dispatch(Action::UiEdit(edit));
    if let Some(why) = app.ui_screens.edit.last_error.clone() {
        return Err(err(code::REFUSED, why));
    }
    let after = app.ui_flow();
    let link = held(&after).map(|l| after.link_json(&l));
    Ok(json!({ "link": link, "was": was, "unsaved": app.ui_screens.edit.dirty_screens() }))
}
