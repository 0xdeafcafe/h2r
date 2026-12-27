//! The page Menus and HUD as the agent API's `menus.*` ([`super::Provider`],
//! registered in [`super::seams`]): which view is up and what is picked in
//! it, what everything is drawn at (the size of the window, how many play,
//! the language, the string IDs in place of the words), every screen and HUD
//! by where a player meets it, the strings one draws, how it moves, the walk
//! through the menus, and its large picture.
//! Each goes through the window's own `Action::Menus`.
//! docs/apps/studio/design/hud-ui.md, "Calls".

use std::path::PathBuf;

use agent_proto::RpcError;
use hud_edit::render::Canvas;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::localization::Language;
use tags::say::Say;

use super::docs::outside_git;
use super::scenario::refused;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::menus::moments::{Moment, SPEEDS};
use crate::app::menus::places::Place;
use crate::app::menus::texts::Text;
use crate::app::menus::{MenusAction, Size, View};
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::app::ui_screens::edit::EditAction;
use crate::app::ui_screens::edit::tracks::Part;
use crate::app::{Action, hud_kit};

#[derive(Default)]
pub struct Menus;

const fn def(name: &'static str, summary: &'static str, params: &'static str, result: &'static str, example: &'static str) -> MethodDef {
    MethodDef { name, summary, params, result, example, planned: None }
}

const STATE: &str = r#"{"view":"flow|screens|design","screen":"string|null","open":"boolean","size":"string","window":"[w,h]","own":"integer","players":"integer","centred":"boolean","safe":"boolean","all_sizes":"boolean","language":"string","words":"text|ids","moment":"string|null","at":"number|null","playing":"boolean","loop":"boolean","speed":"number","piece":"string|null","walk":{"on":"boolean","lit":"integer","said":"string","ask":"[{words,screen}]"}}"#;

/// A screen is `menu:<tag>` of the game's, `ours:<name>`, `hud:<tag>` or
/// `package:<HUD>`, as `menus.list` gives them.
const METHODS: &[MethodDef] = &[
    def(
        m::MENUS_READ,
        "The page Menus and HUD: the view that is up (flow, screens, design), the screen or HUD picked (menu:<tag>, ours:<name>, hud:<tag> or package:<HUD>) and whether it is open, and what everything is drawn at. `window` is in pixels at 480 lines",
        "{}",
        STATE,
        "{}",
    ),
    def(
        m::MENUS_SET,
        "Change the page Menus and HUD, which comes in front. `screen` picks one, and `view` puts a view up: design opens the one picked. `size` is 480p, 720p, 1080p, 21:9, phone, browser, headset or own, and `own` how wide that one is for its 480 lines (640 to 1600). `players` 1 to 4 share the screen, `centred` is the game's setting HUD Position. `language` is a code (en, ja, de, fr, es, it, ko, zh, pt), longest (each text in its longest language) or stretched (the English drawn out). `words` ids draws the string IDs in their place. `moment` is one of open, close, picked, pressed, back, waiting of a menu, or shield-down, low-shield, pick-up, reload, damage of a HUD, or rest; `at` holds it that many seconds in, and `playing` plays it. `loop` starts it over, `speed` is 0.25, 0.5, 1 or 2, and `piece` a line of menus.motion that moves alone (null: all of them)",
        r#"{"screen?":"string","view?":"string","size?":"string","own?":"integer","players?":"integer 1..4","centred?":"boolean","safe?":"boolean","all_sizes?":"boolean","language?":"string","words?":"text|ids","moment?":"string","at?":"number","playing?":"boolean","loop?":"boolean","speed?":"number","piece?":"string|null"}"#,
        STATE,
        r#"{"size":"720p","language":"longest"}"#,
    ),
    def(
        m::MENUS_LIST,
        "Every screen and HUD by the place a player meets it in (main-menu, lobby, campaign, forge, in-game, hud, parts). The game's own screens need the disc, its HUDs a level or the disc. `empty` marks a HUD that draws nothing",
        r#"{"place?":"string"}"#,
        r#"{"places":"[{place,name,screens:[{screen,name,changed,empty}]}]"}"#,
        r#"{"place":"main-menu"}"#,
    ),
    def(
        m::MENUS_TEXTS,
        "The strings the screen or HUD picked draws (`screen` picks one first): the piece, the string ID, its map, its words by language, and with `uses` where else it is drawn. A HUD has to be open. Screens of ours and HUDs of packages have words of their own, and answer none",
        r#"{"screen?":"string","uses?":"boolean"}"#,
        r#"{"screen":"string","texts":"[{piece,id,name,map,words:{code: text},changed,uses:[{screen,piece}]}]"}"#,
        r#"{"screen":"ours:account"}"#,
    ),
    def(
        m::MENUS_TYPE,
        "Type over a text of the screen or HUD picked, as over the picture: its string says `words` in `language` (the one shown without it) wherever it is drawn, as a draft doc.save or strings.draft.save writes. Without `words` it says what it did. Of a screen of ours its file's text changes. One undo step",
        r#"{"screen?":"string","piece":"string","words?":"string","language?":"string"}"#,
        r#"{"screen":"string","piece":"string","words":"string|null"}"#,
        r#"{"screen":"ours:kit.example","piece":"title","words":"Example One"}"#,
    ),
    def(
        m::MENUS_RENDER,
        "Draw the screen or HUD picked (`screen` picks one first) as the page shows it, at the size, in the words, for the players and at the moment of menus.set, to a PNG (default: the cache directory's studio/menus/; never into a Git checkout). `windows` says where each window of it is with all_sizes",
        r#"{"screen?":"string","out?":"string"}"#,
        r#"{"screen":"string","path":"string","width":"integer","height":"integer","windows":"[{name,at}]"}"#,
        r#"{"screen":"ours:account","out":"$OUT/menus.png"}"#,
    ),
    def(
        m::MENUS_MOTION,
        "What each piece of the screen or HUD picked does over a moment of it (`moment` as in menus.set, which it sets): when it starts and ends in seconds, its keys (what shows, 0 to 1, and how far right and up it is moved) and the track of the tag it plays. `still` says why nothing moves, `fixed` why nothing of it can be changed. A HUD's are an example: the game's code moves it",
        r#"{"screen?":"string","moment?":"string"}"#,
        r#"{"screen":"string","moment":"string","length":"number","still":"string|null","fixed":"string|null","lines":"[{line,piece,name,does,from,to,keys:[{key,at,shows,right,up}],period_ms,track,shared}]"}"#,
        r#"{"screen":"ours:account","moment":"open"}"#,
    ),
    def(
        m::MENUS_TRACK,
        "Change how a piece of the game's menu picked moves over the moment that is set, by its `line` of menus.motion: `period_ms`, or of its key `key` what `shows` (0 to 1) and how far `right` and `up` it is, in UI units. It is written to the tag that holds the track, so every piece that plays it moves so. Keys are evenly spaced over the period. One undo step",
        r#"{"line":"integer","period_ms?":"number","key?":"integer","shows?":"number","right?":"number","up?":"number"}"#,
        r#"{"line":"integer","edits":"integer"}"#,
        r#"{"line":0,"period_ms":250}"#,
    ),
    def(
        m::MENUS_PRESS,
        "Go through the menus in the picture as a player does: `press` is up, down, left, right, a, b, x, y, start or back on the screen picked, and the first one starts the walk. Where a press may lead to more than one screen `ask` of the state lists them, and `take` goes on to one. `on` false ends the walk. No game runs. The next screen is there once the page has drawn the one before going",
        r#"{"press?":"string","take?":"string","on?":"boolean"}"#,
        STATE,
        r#"{"on":false}"#,
    ),
];

impl Provider for Menus {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MENUS_READ => Some(Ok(state(app))),
            m::MENUS_SET => Some(set(app, &p)),
            m::MENUS_LIST => Some(list(app, &p)),
            m::MENUS_TEXTS => Some(texts(app, &p)),
            m::MENUS_TYPE => Some(type_over(app, &p)),
            m::MENUS_RENDER => Some(render(app, &p)),
            m::MENUS_MOTION => Some(motion(app, &p)),
            m::MENUS_TRACK => Some(track(app, &p)),
            m::MENUS_PRESS => Some(press(app, &p)),
            _ => None,
        }
    }
}

fn bad(words: String) -> RpcError {
    err(code::INVALID_PARAMS, words)
}

fn key_of(front: &Front) -> String {
    match front {
        Front::Menu(tag) => format!("menu:{tag}"),
        Front::Ours(name) => format!("ours:{name}"),
        Front::Hud(tag) => format!("hud:{tag}"),
        Front::Package(name) => format!("package:{name}"),
        Front::Parts => String::new(),
    }
}

/// The screen or HUD `key` names, which has to be there.
fn front(app: &mut App, key: &str) -> Result<Front, RpcError> {
    let (kind, name) = key.split_once(':').ok_or_else(|| bad(format!("screen: {key:?} starts with none of menu:, ours:, hud: and package:")))?;
    let name = name.to_owned();
    let (front, there) = match kind {
        "menu" => {
            app.sync_ui_disc();
            let there = app.ui_screens.retail().contains(&name);
            (Front::Menu(name), there)
        }
        "ours" => {
            let there = !crate::app::menus::states_of(&name).is_empty();
            (Front::Ours(name), there)
        }
        "hud" => {
            let there = app.menus_huds().iter().any(|hud| hud.name == name);
            (Front::Hud(name), there)
        }
        "package" => {
            let there = hud_kit::names(app).iter().any(|(_, hud)| *hud == name);
            (Front::Package(name), there)
        }
        _ => return Err(bad(format!("screen: {kind:?} is none of menu, ours, hud and package"))),
    };
    if there { Ok(front) } else { Err(bad(format!("no screen {key:?} (menus.list has them)"))) }
}

fn language(code: &str) -> Result<Language, RpcError> {
    code.parse().map_err(|e| bad(format!("language: {e}")))
}

fn say(word: &str) -> Result<Say, RpcError> {
    match word {
        "longest" => Ok(Say::Longest),
        "stretched" => Ok(Say::Stretched),
        code => language(code).map(Say::In),
    }
}

fn say_key(say: Say) -> &'static str {
    match say {
        Say::Longest => "longest",
        Say::Stretched => "stretched",
        say => say.language().unwrap_or(Language::English).code(),
    }
}

fn state(app: &App) -> Value {
    let menus = &app.menus;
    let moment = app.menus_picked().and_then(|front| menus.play.moment(&front)).filter(|_| menus.play.shows);
    let ask: Vec<Value> = menus.walk.ask.iter().map(|(words, front)| json!({"words": words, "screen": key_of(front)})).collect();
    json!({
        "view": app.menus_view().key(),
        "screen": app.menus_picked().as_ref().map(key_of),
        "open": app.menus_open().is_some(),
        "size": menus.size.key(),
        "window": menus.window().size,
        "own": menus.own,
        "players": menus.players,
        "centred": app.shapes.centred,
        "safe": menus.safe,
        "all_sizes": app.shapes_shown(),
        "language": say_key(menus.say),
        "words": if menus.ids { "ids" } else { "text" },
        "moment": moment.map(Moment::key),
        "at": moment.map(|_| menus.play.at),
        "playing": menus.play.on,
        "loop": menus.play.round,
        "speed": menus.play.speed,
        "piece": menus.play.alone,
        "walk": {"on": menus.walk.on, "lit": menus.walk.lit, "said": menus.walk.said, "ask": ask},
    })
}

fn act(app: &mut App, action: MenusAction) -> Result<(), RpcError> {
    app.perform(Action::Menus(action), false).map(drop).map_err(refused)
}

/// Picks the screen the call names, unless it is.
fn pick(app: &mut App, p: &P) -> Result<Front, RpcError> {
    if let Some(key) = p.opt_str("screen")? {
        let front = front(app, key)?;
        if app.menus_picked().as_ref() != Some(&front) {
            act(app, MenusAction::Pick(front))?;
        }
    }
    app.menus_picked().ok_or_else(|| bad("no screen is picked: give screen (menus.list has them)".to_owned()))
}

fn set(app: &mut App, p: &P) -> Reply {
    // Everything is read before anything is changed.
    let to = p.opt_str("screen")?.map(|key| front(app, key)).transpose()?;
    let view = p.opt_str("view")?.map(|key| View::from_key(key).ok_or_else(|| bad(format!("view: {key:?} is none of flow, screens and design")))).transpose()?;
    let sizes = || Size::ALL.map(Size::key).join(", ");
    let size = p.opt_str("size")?.map(|key| Size::from_key(key).ok_or_else(|| bad(format!("size: {key:?} is none of {}", sizes())))).transpose()?;
    let own = p.opt_u64("own")?;
    let players = p.opt_u64("players")?;
    if players.is_some_and(|n| !(1..=4).contains(&n)) {
        return Err(bad("players: 1 to 4 share a screen".to_owned()));
    }
    let said = p.opt_str("language")?.map(say).transpose()?;
    let ids = match p.opt_str("words")? {
        None => None,
        Some("text") => Some(false),
        Some("ids") => Some(true),
        Some(word) => return Err(bad(format!("words: {word:?} is neither text nor ids"))),
    };
    let flag = |key: &str| if p.has(key) { p.bool(key).map(Some) } else { Ok(None) };
    let (centred, safe, all) = (flag("centred")?, flag("safe")?, flag("all_sizes")?);
    let (plays, round) = (flag("playing")?, flag("loop")?);
    let (at, speed) = (p.opt_f32("at")?, p.opt_f32("speed")?);
    // Null is a value of its own: all of them.
    let alone = p.0.get("piece").map(|_| p.opt_str("piece").map(|id| id.map(str::to_owned))).transpose()?;
    if speed.is_some_and(|to| SPEEDS.iter().all(|(speed, _)| *speed != to)) {
        return Err(bad("speed: 0.25, 0.5, 1 or 2".to_owned()));
    }
    let of = to.clone().or_else(|| app.menus_picked());
    let when = p.opt_str("moment")?.map(|key| if key == "rest" { Ok(None) } else { moment(of.as_ref(), key).map(Some) }).transpose()?;

    let mut acts = Vec::new();
    acts.extend(to.map(MenusAction::Pick));
    acts.extend(own.map(|wide| MenusAction::Own(u32::try_from(wide).unwrap_or(u32::MAX))));
    acts.extend(size.map(MenusAction::Size));
    acts.extend(players.map(|n| MenusAction::Players(n as u8)));
    acts.extend(said.map(MenusAction::Say));
    acts.extend(ids.map(MenusAction::Ids));
    acts.extend(safe.map(MenusAction::Safe));
    acts.extend(all.map(MenusAction::AllSizes));
    for action in acts {
        act(app, action)?;
    }
    // The page comes in front, in the view it was in.
    let view = view.unwrap_or_else(|| app.menus_view());
    if view != app.menus_view() || !app.of_menus(app.front_page()) {
        act(app, MenusAction::View(view))?;
    }
    if let Some(centred) = centred {
        app.shapes.centred = centred;
    }
    let length = app.menus_picked().and_then(|front| {
        match when {
            Some(Some(moment)) => app.menus.play.pick(moment),
            Some(None) => app.menus.play.rest(),
            None => {}
        }
        app.menus_motion(&front)
    });
    let play = &mut app.menus.play;
    play.round = round.unwrap_or(play.round);
    play.speed = speed.unwrap_or(play.speed);
    if let Some(alone) = alone {
        play.alone = alone;
    }
    if let Some(at) = at {
        play.hold(at);
    }
    if let (Some(on), Some(motion)) = (plays, length)
        && on != play.on
    {
        play.toggle(motion.length);
    }
    Ok(state(app))
}

fn moment(front: Option<&Front>, key: &str) -> Result<Moment, RpcError> {
    let all = front.map_or(&[][..], Moment::of);
    Moment::from_key(key).filter(|m| all.contains(m)).ok_or_else(|| {
        let there: Vec<&str> = all.iter().map(|m| m.key()).collect();
        bad(format!("moment: {key:?} is none of what the one picked has ({})", there.join(", ")))
    })
}

fn motion(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    if let Some(key) = p.opt_str("moment")? {
        let to = moment(Some(&front), key)?;
        app.menus.play.pick(to);
    }
    let of = app.menus.play.moment(&front).ok_or_else(|| bad("its package names the moments of it (hud.kit.read has them)".to_owned()))?;
    let motion = app.menus_motion(&front).ok_or_else(|| err(code::FAILED, "it is still being read from the disc"))?;
    let lines: Vec<Value> = motion
        .lines
        .iter()
        .enumerate()
        .map(|(n, l)| {
            let keys: Vec<Value> = l.keys.iter().map(|k| json!({"key": k.n, "at": k.at, "shows": k.alpha, "right": k.shift[0], "up": k.shift[1]})).collect();
            json!({
                "line": n, "piece": l.id, "name": l.name, "does": l.does, "from": l.from, "to": l.to, "keys": keys,
                "period_ms": l.period_ms, "track": l.place.map(|place| format!("{place:?}")), "shared": l.shared,
            })
        })
        .collect();
    Ok(json!({"screen": key_of(&front), "moment": of.key(), "length": motion.length, "still": motion.still, "fixed": motion.fixed, "lines": lines}))
}

fn track(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let motion = app.menus_motion(&front).ok_or_else(|| bad("nothing of it moves".to_owned()))?;
    if let Some(why) = &motion.fixed {
        return Err(err(code::REFUSED, why.clone()));
    }
    let n = p.u64("line")?;
    let line = usize::try_from(n).ok().and_then(|n| motion.lines.get(n)).ok_or_else(|| bad(format!("line: menus.motion has no line {n}")))?;
    let place = line.place.ok_or_else(|| bad(format!("line: {} plays no track of a tag", line.id)))?;
    let mut parts: Vec<(Part, f32)> = p.opt_f32("period_ms")?.map(|to| (Part::Period, to)).into_iter().collect();
    let (shows, right, up) = (p.opt_f32("shows")?, p.opt_f32("right")?, p.opt_f32("up")?);
    if shows.is_some() || right.is_some() || up.is_some() {
        let key = usize::try_from(p.u64("key")?).unwrap_or(usize::MAX);
        if line.keys.iter().all(|k| k.n != key) {
            return Err(bad(format!("key: {} has {} keys, from 0", line.id, line.keys.len())));
        }
        parts.extend(shows.map(|to| (Part::Alpha(key), to)));
        parts.extend(right.map(|to| (Part::Right(key), to)));
        parts.extend(up.map(|to| (Part::Up(key), to)));
    }
    if parts.is_empty() {
        return Err(bad("give period_ms, or a key and what it shows or where it is".to_owned()));
    }
    let edits = parts.len();
    for (part, to) in parts {
        app.perform(Action::UiEdit(EditAction::SetTrack { place, part, to, merge: true }), false).map_err(refused)?;
    }
    app.perform(Action::UiEdit(EditAction::Seal), false).map_err(refused)?;
    Ok(json!({"line": n, "edits": edits}))
}

fn press(app: &mut App, p: &P) -> Reply {
    if p.has("on") {
        act(app, MenusAction::Play(p.bool("on")?))?;
    }
    if let Some(key) = p.opt_str("take")? {
        let to = front(app, key)?;
        if app.menus.walk.ask.iter().all(|(_, front)| *front != to) {
            return Err(bad(format!("take: {key:?} is none of what the last press may lead to")));
        }
        act(app, MenusAction::Take(to))?;
    }
    if let Some(key) = p.opt_str("press")? {
        let input = match key {
            "up" => Input::Up,
            "down" => Input::Down,
            "left" => Input::Left,
            "right" => Input::Right,
            "a" => Input::A,
            "b" => Input::B,
            "x" => Input::X,
            "y" => Input::Y,
            "start" => Input::Start,
            "back" => Input::Back,
            _ => return Err(bad(format!("press: {key:?} is none of up, down, left, right, a, b, x, y, start and back"))),
        };
        act(app, MenusAction::Press(input))?;
    }
    Ok(state(app))
}

fn list(app: &mut App, p: &P) -> Reply {
    let only = p.opt_str("place")?;
    if let Some(key) = only.filter(|key| Place::ALL.iter().all(|place| place.key() != *key)) {
        return Err(bad(format!("place: {key:?} is none of {}", Place::ALL.map(Place::key).join(", "))));
    }
    app.sync_ui_disc();
    let wants = |place: Place| only.is_none_or(|key| key == place.key());
    let place = |place: Place, screens: Vec<Value>| json!({"place": place.key(), "name": place.words().0, "screens": screens});
    let mut places: Vec<Value> = app
        .menus_screens()
        .into_iter()
        .filter(|(at, _)| wants(*at))
        .map(|(at, rows)| place(at, rows.iter().map(|row| json!({"screen": key_of(&row.front), "name": row.name, "changed": row.changed, "empty": false})).collect()))
        .collect();
    if wants(Place::Hud) {
        let named = |front: Front, empty: bool| json!({"screen": key_of(&front), "name": crate::app::menus::places::name_of(&front), "changed": false, "empty": empty});
        let mut huds: Vec<Value> = app.menus_huds().into_iter().map(|hud| named(Front::Hud(hud.name), hud.empty)).collect();
        huds.extend(hud_kit::names(app).into_iter().map(|(_, name)| named(Front::Package(name.to_owned()), false)));
        places.push(place(Place::Hud, huds));
    }
    Ok(json!({ "places": places }))
}

fn words(text: &Text) -> Value {
    let said = Language::ALL.into_iter().filter_map(|l| Some((l.code().to_owned(), json!(text.words[l as usize].as_ref()?))));
    Value::Object(said.collect())
}

fn texts(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let uses = p.has("uses") && p.bool("uses")?;
    app.menus_follow_words();
    let mut rows = Vec::new();
    for text in app.menus_texts(&front) {
        let mut row = json!({
            "piece": text.piece, "id": format!("{:#010x}", text.id), "name": text.name, "map": text.map,
            "words": words(&text), "changed": text.words != text.saved,
        });
        if uses {
            let at = app.menus_text_uses(&front, &text);
            row["uses"] = at.iter().map(|(front, piece)| json!({"screen": key_of(front), "piece": piece})).collect();
        }
        rows.push(row);
    }
    Ok(json!({"screen": key_of(&front), "texts": rows}))
}

fn type_over(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let piece = p.str("piece")?;
    let said = p.opt_str("words")?;
    let language = p.opt_str("language")?.map(language).transpose()?.unwrap_or(app.menus.language);
    if matches!(front, Front::Ours(_)) {
        let id = piece.to_owned();
        let edit = said.map_or(EditAction::Revert(Some(id.clone())), |text| EditAction::SetText { id, text: text.to_owned() });
        app.perform(Action::UiEdit(edit), false).map_err(refused)?;
        return Ok(json!({"screen": key_of(&front), "piece": piece, "words": said}));
    }
    app.menus_follow_words();
    let text = app.menus_text(&front, piece).ok_or_else(|| bad(format!("{piece:?} draws no string (menus.texts lists those that do)")))?;
    app.string_drafts.seal();
    match said {
        Some(words) => app.menus_type(&text, language, words),
        None => app.menus_type_back(&text, language),
    }
    app.string_drafts.seal();
    app.menus_follow_words();
    let now = app.menus_text(&front, piece).and_then(|text| text.words[language as usize].clone());
    Ok(json!({"screen": key_of(&front), "piece": piece, "words": now}))
}

fn render(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let out = match p.opt_str("out")? {
        Some(out) => PathBuf::from(out),
        None => {
            let name: String = key_of(&front).chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
            studio_proto::output_dir().join("menus").join(format!("{name}-{}-{}.png", app.menus.size.key().replace(':', "-"), say_key(app.menus.say)))
        }
    };
    outside_git(&out)?;
    app.menus_follow_words();
    let seen = match app.menus_seen(&front) {
        Some(Ok(seen)) => seen,
        Some(Err(why)) => return Err(err(code::FAILED, why)),
        None => return Err(err(code::FAILED, "it is still being read from the disc")),
    };
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    let of = &seen.picture;
    let canvas = Canvas { width: of.width, height: of.height, rgba: of.rgba.clone() };
    canvas.write_png(&out).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
    let windows: Vec<Value> = seen.frames.iter().map(|(name, at)| json!({"name": name, "at": at})).collect();
    Ok(json!({"screen": key_of(&front), "path": out.display().to_string(), "width": of.width, "height": of.height, "windows": windows}))
}
