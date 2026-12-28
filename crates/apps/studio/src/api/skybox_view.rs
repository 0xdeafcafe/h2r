//! `skybox.view` (docs/apps/studio/design/skybox.md, "Calls"): where the
//! Skybox screen looks at the sky from, the hand it has, the pane in front and
//! the window that opens a sky, for a capture of any of them.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::level_sky::{level, refused};
use super::skybox::two;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::panes::Place;
use crate::app::shell::Page;
use crate::app::sky_screen::{ACROSS, FAR, From, Hand, PANES};

const HANDS: [(&str, Hand); 4] = [("pick", Hand::Pick), ("move", Hand::Move), ("turn", Hand::Turn), ("size", Hand::Size)];
const FROMS: [(&str, From); 2] = [("level", From::Level), ("outside", From::Outside)];

const VIEW: MethodDef = def(
    m::SKYBOX_VIEW,
    "What the Skybox screen shows, or have it show something else. For a capture with `shell.capture`, which has it from the next frame; with no params it is only read, and any of them brings the screen in front. `from` level is the sky from inside the level and outside the whole of it; `look` and `orbit` are which way each looks, degrees round and up, `across` how many degrees the first sees (10 to 110) and `far` how far off the second is, in the sky's own radii (1.2 to 6). `stand` is one of `stands`, or an empty string for the middle of the level. `hand` is the tool the pointer has. `day_below` docks The day under the right pane so it can share the screen with the pieces library, or returns it to its usual foot when false. `pane` comes in front of those of its place. `window` opens the window of the game's skies, on the sky of a map when it names one, and false closes it. What is picked is skybox.select's and the hour env.set's. REFUSED for a place or a map that is not there",
    r#"{"from?":"level|outside","look?":"[round,up]","across?":"number","orbit?":"[round,up]","far?":"number","stand?":"string","hand?":"pick|move|turn|size","pane?":"layers|picked|sky|history|day|pieces","day_below?":"boolean","window?":"boolean|string (a map)"}"#,
    r#"{"from":"level|outside","look":"[round,up]","across":"number","orbit":"[round,up]","far":"number","stand":"string|null","stands":"[string]","hand":"pick|move|turn|size","day_below":"boolean","window":"boolean","in_front":"boolean"}"#,
    r#"{"from":"outside","hand":"turn","pane":"day"}"#,
);

pub struct SkyboxViewApi;

impl Provider for SkyboxViewApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![VIEW]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::SKYBOX_VIEW).then(|| level(app).and_then(|()| view(app, &P(params))))
    }
}

/// The one of `all` that `key` names.
fn named<T: Copy>(p: &P, key: &str, all: &[(&str, T)]) -> Result<Option<T>, agent_proto::RpcError> {
    let Some(word) = p.opt_str(key)? else { return Ok(None) };
    let found = all.iter().find(|(name, _)| *name == word).map(|(_, value)| *value);
    let names: Vec<&str> = all.iter().map(|(name, _)| *name).collect();
    found.map(Some).ok_or_else(|| err(code::INVALID_PARAMS, format!("{key}: one of {}, not {word:?}", names.join(", "))))
}

/// The window, as it is asked for.
enum Window {
    Open(Option<String>),
    Close,
}

fn window(app: &App, p: &P) -> Result<Option<Window>, agent_proto::RpcError> {
    match p.get("window") {
        None => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(Window::Open(None))),
        Some(Value::Bool(false)) => Ok(Some(Window::Close)),
        Some(Value::String(map)) if app.sky_maps().contains(map) => Ok(Some(Window::Open(Some(map.clone())))),
        Some(Value::String(map)) => Err(refused(format!("no level of the open disc is called {map:?}"))),
        Some(_) => Err(err(code::INVALID_PARAMS, "window: true, false or a map")),
    }
}

fn view(app: &mut App, p: &P) -> Reply {
    // All of it is read before any of it is done.
    let (from, hand) = (named(p, "from", &FROMS)?, named(p, "hand", &HANDS)?);
    let pane = named(p, "pane", &PANES.map(|id| (id, id)))?;
    let day_below = p.has("day_below").then(|| p.bool("day_below")).transpose()?;
    if day_below.is_some() && app.frame.panel.locked {
        return Err(refused("the layout is locked: unlock it in View → Layout first"));
    }
    let (look, orbit) = (two(p, "look")?, two(p, "orbit")?);
    let (across, far) = (p.opt_f32("across")?, p.opt_f32("far")?);
    for (key, value, [least, most]) in [("across", across, ACROSS), ("far", far, FAR)] {
        if value.is_some_and(|v| !(least..=most).contains(&v)) {
            return Err(err(code::INVALID_PARAMS, format!("{key}: {least} to {most}")));
        }
    }
    let stand = match p.opt_str("stand")? {
        None => None,
        Some("") => Some(None),
        Some(name) if app.sky_spots().iter().any(|s| s.0 == name) => Some(Some(name.to_owned())),
        Some(name) => return Err(refused(format!("the level has no place called {name:?}"))),
    };
    let window = window(app, p)?;

    let asks = p.0.as_object().is_some_and(|all| all.values().any(|v| !v.is_null()));
    if asks && app.front_page() != Page::Sky {
        app.open_skybox(None).map_err(refused)?;
    }
    if let Some(below) = day_below {
        let place = if below { Place::Below } else { Place::Foot };
        let layout = app.frame.panes.edit("skybox");
        layout.dock("day", place, Place::Foot);
    }
    let screen = &mut app.sky_screen;
    screen.from = from.unwrap_or(screen.from);
    screen.hand = hand.unwrap_or(screen.hand);
    screen.look_to(look.unwrap_or(screen.look), across.unwrap_or(screen.across));
    screen.orbit_to(orbit.unwrap_or(screen.orbit), far.unwrap_or(screen.far));
    if let Some(stand) = stand {
        screen.stand = stand;
    }
    screen.pane = pane.or(screen.pane);
    match window {
        Some(Window::Open(map)) => {
            (screen.window, screen.window_ask) = (true, Some(true));
            if map.is_some() {
                app.sky_shelf.open = map;
            }
        }
        Some(Window::Close) => (screen.window, screen.window_ask) = (false, Some(false)),
        None => {}
    }
    Ok(shown(app))
}

fn shown(app: &mut App) -> Value {
    let stands: Vec<String> = app.sky_spots().iter().map(|s| s.0.clone()).collect();
    let in_front = app.front_page() == Page::Sky;
    let screen = &app.sky_screen;
    json!({
        "from": FROMS.iter().find(|f| f.1 == screen.from).map(|f| f.0),
        "look": screen.look,
        "across": screen.across,
        "orbit": screen.orbit,
        "far": screen.far,
        "stand": screen.stand,
        "stands": stands,
        "hand": HANDS.iter().find(|h| h.1 == screen.hand).map(|h| h.0),
        "day_below": app.frame.panes.layout("skybox").moved.get("day") == Some(&Place::Below),
        "window": in_front && screen.window,
        "in_front": in_front,
    })
}
