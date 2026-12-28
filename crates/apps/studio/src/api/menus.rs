//! The page Menus and HUD as the agent API's `menus.*` ([`super::Provider`],
//! registered in [`super::seams`]): which view is up and what is picked in
//! it, what everything is drawn at (the size of the window, how many play,
//! the language, the string IDs in place of the words), every screen and HUD
//! by where a player meets it, the strings one draws, how it moves, the walk
//! through the menus, what is wrong with one and what puts it right, how far
//! its pieces are from each other, what covers what, and its large picture.
//! Each goes through the window's own `Action::Menus`.
//! docs/apps/studio/design/hud-ui.md, "Calls".

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_proto::RpcError;
use hud_edit::render::Canvas;
use ::hud_kit::parts as hud_parts;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::localization::Language;
use tags::say::Say;

use super::docs::outside_git;
use super::scenario::refused;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::map_pack::Picture;
use crate::app::menus::elsewhere::Where;
use crate::app::menus::kit::{Ask, IconTo, Tab};
use crate::app::menus::measure;
use crate::app::menus::moments::{Moment, SPEEDS};
use crate::app::menus::parts::PartTo;
use crate::app::menus::places::Place;
use crate::app::menus::texts::Text;
use crate::app::menus::{MenusAction, Size, View};
use crate::app::package_hud::PackageHudAction;
use crate::app::pieces::{Check, Fix, Front, Piece, SIZE};
use crate::app::screen_kit::ui_kit::icons;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::app::screen_kit::ui_kit::parts;
use crate::app::screen_kit::ui_kit::views::{self, Options, ViewDef};
use crate::app::ui_screens::edit::EditAction;
use crate::app::ui_screens::edit::tracks::Part;
use crate::app::ui_screens::edit::view::value_of;
use crate::app::{Action, hud_kit};

#[derive(Default)]
pub struct Menus;

const fn def(name: &'static str, summary: &'static str, params: &'static str, result: &'static str, example: &'static str) -> MethodDef {
    MethodDef { name, summary, params, result, example, planned: None }
}

const STATE: &str = r#"{"view":"flow|screens|design","button":"string|null","strings":"object|null","backdrop":"boolean","backdrop_pending":"boolean","backdrop_detail":"string|null","screen":"string|null","open":"boolean","size":"string","window":"[w,h]","own":"integer","players":"integer","centred":"boolean","safe":"boolean","all_sizes":"boolean","language":"string","words":"text|ids","moment":"string|null","at":"number|null","playing":"boolean","loop":"boolean","speed":"number","piece":"string|null","measure":"boolean","layers_apart":"boolean","pieces_by_layer":"boolean","walk":{"on":"boolean","lit":"integer","said":"string","ask":"[{words,screen}]"}}"#;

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
        "Change the page Menus and HUD, which comes in front. `screen` picks one, and `view` puts a view up: design opens the one picked. In Flow, `button` selects a port of that screen from flow.graph. In Screens, `query` filters the level strings, `string` selects a name or ID and `use` follows a zero-based index in strings.uses. `pane` opens animation, checks, placement or views. For a level HUD in Design, `backdrop` takes one HUD-free picture of the paired game or returns to the plain background. `size` is 480p, 720p, 1080p, 21:9, phone, browser, headset or own, and `own` how wide that one is for its 480 lines (640 to 1600). `players` 1 to 4 share the screen, `centred` is the game's setting HUD Position. `language` is a code (en, ja, de, fr, es, it, ko, zh, pt), longest (each text in its longest language) or stretched (the English drawn out). `words` ids draws the string IDs in their place. `moment` is one of open, close, picked, pressed, back, waiting of a menu, or shield-down, low-shield, pick-up, reload, damage of a HUD, or rest; `at` holds it that many seconds in, and `playing` plays it. `loop` starts it over, `speed` is 0.25, 0.5, 1 or 2, and `piece` a line of menus.motion that moves alone (null: all of them). In Design `measure` draws the rulers and the distances, `layers_apart` the layers apart from each other, and `pieces_by_layer` lists the pieces by what covers what. `kit` brings the Kit pane in front on its views, parts or icons, or on one of them (views:list, parts:note, icons:crown)",
        r#"{"screen?":"string","view?":"string","button?":"string|null","string?":"string","string_index?":"integer (position in strings.list for the query and language)","query?":"string","use?":"integer","pane?":"animation|checks|placement|views","backdrop?":"boolean","size?":"string","own?":"integer","players?":"integer 1..4","centred?":"boolean","safe?":"boolean","all_sizes?":"boolean","language?":"string","words?":"text|ids","moment?":"string","at?":"number","playing?":"boolean","loop?":"boolean","speed?":"number","piece?":"string|null","measure?":"boolean","layers_apart?":"boolean","pieces_by_layer?":"boolean","kit?":"string"}"#,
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
        r#"{"screen":"ours:kit.choices"}"#,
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
        r#"{"screen":"ours:kit.choices","out":"$OUT/menus.png"}"#,
    ),
    def(
        m::MENUS_MOTION,
        "What each piece of the screen or HUD picked does over a moment of it (`moment` as in menus.set, which it sets): when it starts and ends in seconds, its keys (what shows, 0 to 1, and how far right and up it is moved) and the track of the tag it plays. `still` says why nothing moves, `fixed` why nothing of it can be changed. A HUD's are an example: the game's code moves it",
        r#"{"screen?":"string","moment?":"string"}"#,
        r#"{"screen":"string","moment":"string","length":"number","still":"string|null","fixed":"string|null","lines":"[{line,piece,name,does,from,to,keys:[{key,at,shows,right,up}],period_ms,track,shared}]"}"#,
        r#"{"screen":"ours:kit.choices","moment":"open"}"#,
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
    def(
        m::MENUS_CHECKS,
        "What the checks find of the screen or HUD picked, at the size and in the words set. `fault` is false for a note, and for what is so in the game as it shipped. `at` is the part that is wrong (left, top, right, bottom at 640 by 480), which is `by` pixels past `side` or into what is there, and `mends` the ways to put it right menus.mend takes. `elsewhere` has the faults that are there in another language, for another number of players or in a window of another size alone, with what menus.set takes to go there. `complete` is false while some of those are still read from the disc",
        r#"{"screen?":"string"}"#,
        r#"{"screen":"string","checks":"[{fault,kind,text,pieces,at,side,by,mends:[string]}]","elsewhere":"[{where,set,fault,kind,text,pieces,at,side,by,mends}]","complete":"boolean"}"#,
        r#"{"screen":"ours:kit.example"}"#,
    ),
    def(
        m::MENUS_MEND,
        "Put a fault of the screen or HUD picked right: the one of `kind` on `piece`, by its `way` (a number among the mends of menus.checks, 0 without it). Without `kind` and `piece` every fault that has a way, one after another. Each is one undo step. One whose words have to be shorter is refused: menus.type writes them",
        r#"{"screen?":"string","kind?":"string","piece?":"string","way?":"integer"}"#,
        r#"{"screen":"string","mended":"[{kind,pieces,by}]","left":"integer"}"#,
        r#"{"screen":"ours:kit.example"}"#,
    ),
    def(
        m::MENUS_MEASURE,
        "The box of a piece of the screen or HUD picked, what it really draws in it (`ink`) and the room round that (`padding`: left, top, right, bottom), and how far it is from what stands beside it on each side: a piece, its panel or the screen. With `to` how far it is from that piece alone. `lines` are those the screens are laid out by. In pixels at 640 by 480",
        r#"{"screen?":"string","piece":"string","to?":"string"}"#,
        r#"{"screen":"string","piece":"string","box":"[4]","ink":"[4]|null","padding":"[4]|null","gaps":"[{side,px,to}]","lines":"[{name,down,at}]"}"#,
        r#"{"screen":"ours:kit.example","piece":"title"}"#,
    ),
    def(
        m::MENUS_LAYERS,
        "What covers what on the screen or HUD picked: the layer each piece is on (0 the lowest, null for one that is not drawn) and the pieces it lies over and under, by what they really draw. The layers drawn apart are written as a PNG",
        r#"{"screen?":"string","out?":"string"}"#,
        r#"{"screen":"string","layers":"integer","pieces":"[{piece,layer,over,under}]","path":"string","width":"integer","height":"integer"}"#,
        r#"{"screen":"ours:kit.example"}"#,
    ),
    def(
        m::MENUS_VIEWS,
        "The views of the kit a screen of ours can be on, as the Kit pane shows them: what each is for, its options with what each takes and has when it is left out, and what a screen has to give it. With `view` that one alone, drawn with sample words and `options` as a PNG. Nothing is changed: menus.use puts a screen on one",
        r#"{"view?":"string","options?":"{option: value}","out?":"string"}"#,
        r#"{"views":"[{view,name,for,options:[{option,name,does,takes,standard}],needs:[{id,words,needed}],page}]","path?":"string","width?":"integer","height?":"integer"}"#,
        r#"{"view":"list","options":{"place":"left"},"out":"$OUT/view.png"}"#,
    ),
    def(
        m::MENUS_ICONS,
        "The icons of the catalogue by the words of `find` (all of them without it), the best match first: what each shows, what to use it for and what not, the maps that have it and the heights it is sharp at. `goes` says what menus.use would do with it on the screen and the piece picked, or `stays` why it does nothing there. `fits` leaves those out",
        r#"{"find?":"string","fits?":"boolean","screen?":"string"}"#,
        r#"{"icons":"[{icon,name,group,means,use,avoid,where,sizes,instead,goes,stays}]"}"#,
        r#"{"find":"crown"}"#,
    ),
    def(
        m::MENUS_USE,
        "Use the kit on the screen picked, each part one undo step. `view` puts a screen of ours on that view, with `options`; without `view` they are options of the view it is on, and null puts one back to what the view has. `icon` goes in the header of a settings dialog of ours, on `piece` (the one picked without it) of a menu or a HUD of the game that is open, or, for a button or a mark of the game's font, at the end of the words of a text of ours; else on the page of a screen of ours. `part` puts a part of the kit on a screen of ours, or a part of a HUD on a HUD of a package. `at` is the top left corner of a part or an icon on the page, in pixels from the page's middle, y up; without it they go where there is room. On a HUD a part is held to the nearest corner and kept in the frame, and one the game places takes no `at`. ui.move, ui.set_text and ui.revert then work on their pieces. What the kit's rules refuse is not done",
        r#"{"screen?":"string","view?":"string","options?":"{option: value|null}","icon?":"string","piece?":"string","part?":"string","at?":"[x,y]"}"#,
        r#"{"screen":"string","view":"string|null","options":"{option: value}","parts":"[{id,part,icon,at,texts}]"}"#,
        r#"{"screen":"ours:layout.list","options":{"place":"left"}}"#,
    ),
    def(
        m::MENUS_PARTS,
        "The parts of the kit, a package's beside its own: what each is for, its size in pixels, its pieces with their own words, and the screens that have it. `goes` is the corner menus.use would give it on the screen picked, or `stays` why it does not go there. With a HUD picked they are the parts of a HUD: `pieces` are the names in its file, `used` the HUDs that have it, and `goes` the corner it is held to with how far from it in each shape of the screen, or `game` where the game places it. With `part` that one alone, drawn as a PNG",
        r#"{"part?":"string","screen?":"string","out?":"string"}"#,
        r#"{"parts":"[{part,name,for,size,pieces:[{piece,words}],used:[string],goes,stays}]","path?":"string","width?":"integer","height?":"integer"}"#,
        r#"{"part":"note","out":"$OUT/part.png"}"#,
    ),
    def(
        m::MENUS_PART,
        "Change the parts of the screen of ours or the HUD of a package picked, one of these a call, each one undo step. `take` takes off the part or the icon a piece is of, and `copy` puts another beside it. `make` makes a part of the kit of `pieces` of the screen, in place of the one named `part`; with `try` it says what that would be and which screens it changes, and does nothing. `drop` takes a part no screen has out of the kit. With none of them it says what the screen has. ui.save writes the kit's file with the screens'. On a HUD `straighten` puts the pieces of a part that moved (`moved`) back where the part has them, `make` says what the part is (`for`) and writes its file and the HUDs at once, and `drop` is refused",
        r#"{"screen?":"string","take?":"string","copy?":"string","straighten?":"string","make?":"{part,name,for?,pieces:[string]}","try?":"boolean","drop?":"string"}"#,
        r#"{"screen":"string","parts":"[{id,part,icon,at,texts}] or [{id,part,pieces,moved:[{piece,in,by}]}]","made?":"{part,name,size,pieces}","changes?":"[{screen,why}]"}"#,
        r#"{"screen":"ours:layout.list"}"#,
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
            m::MENUS_CHECKS => Some(checks(app, &p)),
            m::MENUS_MEND => Some(mend(app, &p)),
            m::MENUS_MEASURE => Some(measured(app, &p)),
            m::MENUS_LAYERS => Some(layers(app, &p)),
            m::MENUS_VIEWS => Some(kit_views(app, &p)),
            m::MENUS_ICONS => Some(kit_icons(app, &p)),
            m::MENUS_USE => Some(kit_use(app, &p)),
            m::MENUS_PARTS => Some(kit_parts(app, &p)),
            m::MENUS_PART => Some(kit_part(app, &p)),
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
        "button": menus.flow_button,
        "backdrop": app.board.backdrop_on(),
        "backdrop_pending": app.board.backdrop_pending(),
        "backdrop_detail": app.board.backdrop_detail(),
        "strings": app.menus_string_state(),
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
        "measure": menus.measure,
        "layers_apart": menus.apart,
        "pieces_by_layer": menus.by_layer,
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
            if app.menus_open().is_some() {
                act(app, MenusAction::Design(front))?;
            } else {
                act(app, MenusAction::Pick(front))?;
            }
        }
    }
    app.menus_picked().ok_or_else(|| bad("no screen is picked: give screen (menus.list has them)".to_owned()))
}

fn set(app: &mut App, p: &P) -> Reply {
    // Everything is read before anything is changed.
    let to = p.opt_str("screen")?.map(|key| {
        // A missing level can be opened from the preview. Until then there
        // is no tag index against which to check the requested HUD.
        if let Some(name) = key.strip_prefix("hud:").filter(|s| !s.trim().is_empty())
            && app.loaded_map().is_none() && app.hud.own().is_none()
            && (p.opt_str("view")? == Some("design") || app.menus_hud_map().is_none())
        {
            return Ok(Front::Hud(name.to_owned()));
        }
        front(app, key)
    }).transpose()?;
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
    let (measure, apart, by_layer) = (flag("measure")?, flag("layers_apart")?, flag("pieces_by_layer")?);
    let kit = p.opt_str("kit")?.map(|key| kit_ask(app, key)).transpose()?;
    let backdrop = flag("backdrop")?;
    let pane = p.opt_str("pane")?;
    let (string, query, usage) = (p.opt_str("string")?, p.opt_str("query")?, p.opt_usize("use")?);
    let string_index = p.opt_usize("string_index")?;
    if string.is_some() && string_index.is_some() {
        return Err(bad("Choose a string name or id, or a string_index".into()));
    }
    let strings = string.is_some() || string_index.is_some() || query.is_some() || usage.is_some();
    if strings && (pane.is_some() || view.is_some_and(|v| v != View::Screens)) {
        return Err(bad("Use the Screens view for the level string table".into()));
    }
    let (at, speed) = (p.opt_f32("at")?, p.opt_f32("speed")?);
    // Null is a value of its own: all of them.
    let alone = p.0.get("piece").map(|_| p.opt_str("piece").map(|id| id.map(str::to_owned))).transpose()?;
    if speed.is_some_and(|to| SPEEDS.iter().all(|(speed, _)| *speed != to)) {
        return Err(bad("speed: 0.25, 0.5, 1 or 2".to_owned()));
    }
    let of = to.clone().or_else(|| app.menus_picked());
    let button = p.opt_str("button")?;
    if let Some(port) = button {
        let graph = app.ui_flow();
        if view.unwrap_or_else(|| app.menus_view()) != View::Flow
            || !of.as_ref().and_then(|f| graph.find(f)).is_some_and(|n| graph.buttons(n).any(|(_, l)| l.port() == port))
        {
            return Err(bad("Pick a button of this screen in Flow. See flow.graph for button names".into()));
        }
    }
    let when = p.opt_str("moment")?.map(|key| if key == "rest" { Ok(None) } else { moment(of.as_ref(), key).map(Some) }).transpose()?;

    // Leaving Design remembers its document. Do that before applying an
    // explicit pick or the old document wins over the requested screen.
    let view = if strings { View::Screens } else { view.unwrap_or_else(|| app.menus_view()) };
    let pane = match pane {
        None => None,
        Some("animation") if view != View::Flow => Some("timeline"),
        Some("checks") if view == View::Design => Some("checks"),
        Some("placement") if view == View::Design && of.as_ref().is_some_and(Front::is_hud) => Some("placement"),
        Some("views") if view == View::Design && of.as_ref().is_some_and(Front::is_menu) => Some("views"),
        Some(_) => return Err(bad("That pane is not available in this view".into())),
    };
    let mut acts = Vec::new();
    match (view, to) {
        (View::Design, Some(front)) => acts.push(MenusAction::Design(front)),
        (view, screen) => {
            if view != app.menus_view() || !app.of_menus(app.front_page()) {
                acts.push(MenusAction::View(view));
            }
            acts.extend(screen.map(MenusAction::Pick));
        }
    }
    acts.extend(own.map(|wide| MenusAction::Own(u32::try_from(wide).unwrap_or(u32::MAX))));
    acts.extend(size.map(MenusAction::Size));
    acts.extend(players.map(|n| MenusAction::Players(n as u8)));
    acts.extend(said.map(MenusAction::Say));
    acts.extend(ids.map(MenusAction::Ids));
    acts.extend(safe.map(MenusAction::Safe));
    acts.extend(all.map(MenusAction::AllSizes));
    acts.extend(measure.map(MenusAction::Measure));
    acts.extend(apart.map(MenusAction::Apart));
    acts.extend(by_layer.map(MenusAction::ByLayer));
    for action in acts {
        act(app, action)?;
    }
    if p.0.get("button").is_some() || p.has("screen") {
        app.menus.flow_button = button.map(str::to_owned);
    }
    if kit.is_some() {
        app.menus.kit = kit;
    }
    if let Some(centred) = centred {
        app.shapes.centred = centred;
    }
    if let Some(on) = backdrop {
        app.hud_backdrop(on).map_err(|why| err(code::REFUSED, why))?;
    }
    if pane.is_some() {
        app.menus.pane = pane;
    }
    if strings {
        app.menus_show_string(string, string_index, query, usage).map_err(|why| err(code::REFUSED, why))?;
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

/// Where the picture `kind` of `front` goes.
fn out_of(app: &App, p: &P, front: &Front, kind: &str) -> Result<PathBuf, RpcError> {
    let out = match p.opt_str("out")? {
        Some(out) => PathBuf::from(out),
        None => {
            let name: String = key_of(front).chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
            studio_proto::output_dir().join("menus").join(format!("{name}-{kind}-{}.png", say_key(app.menus.say)))
        }
    };
    outside_git(&out)?;
    Ok(out)
}

fn write(out: &Path, of: &Picture) -> Result<(), RpcError> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    let canvas = Canvas { width: of.width, height: of.height, rgba: of.rgba.clone() };
    canvas.write_png(out).map_err(|e| err(code::FAILED, format!("{e:#}")))
}

/// The pieces of `front`, drawn.
fn pieces(app: &mut App, front: &Front) -> Result<Arc<Vec<Piece>>, RpcError> {
    app.menus_follow_words();
    app.pieces(front).ok_or_else(|| err(code::FAILED, "it is still being read from the disc, or has nothing to draw"))
}

fn check(c: &Check) -> Value {
    let mends: Vec<&str> = c.mends.iter().map(|m| m.words.as_str()).collect();
    json!({
        "fault": c.warning, "kind": c.kind, "text": c.text, "pieces": c.pieces, "at": c.at,
        "side": c.past.map(|(side, _)| side.key()), "by": c.past.map(|(_, by)| by), "mends": mends,
    })
}

fn checks(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    pieces(app, &front)?;
    let mut last = None;
    // One place a time. The same number left twice waits for the disc.
    while app.menus_look(&front) {
        if last.replace(app.menus.elsewhere.left()) == Some(app.menus.elsewhere.left()) {
            break;
        }
    }
    let now = app.piece_checks(&front);
    let there: Vec<Value> = app
        .menus
        .elsewhere
        .others(&now)
        .map(|(at, c)| {
            let mut out = check(c);
            out["where"] = json!(at.words());
            out["set"] = match at {
                Where::Say(say) => json!({"language": say_key(say)}),
                Where::Players(n) => json!({"players": n}),
                Where::Size(size) => json!({"size": size.key()}),
            };
            out
        })
        .collect();
    let now: Vec<Value> = now.iter().map(check).collect();
    Ok(json!({"screen": key_of(&front), "checks": now, "elsewhere": there, "complete": app.menus.elsewhere.done()}))
}

fn mend(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    pieces(app, &front)?;
    let (kind, piece) = (p.opt_str("kind")?, p.opt_str("piece")?);
    let way = usize::try_from(p.opt_u64("way")?.unwrap_or(0)).unwrap_or(usize::MAX);
    let faults = |app: &mut App| app.piece_checks(&front).into_iter().filter(|c| c.warning).collect::<Vec<_>>();
    let mut mended = Vec::new();
    if kind.is_some() || piece.is_some() {
        let asked = |c: &Check| kind.is_none_or(|k| c.kind == k) && piece.is_none_or(|id| c.pieces.iter().any(|at| at == id));
        let found = faults(app).into_iter().find(asked).ok_or_else(|| bad("no such fault (menus.checks has them)".to_owned()))?;
        let by = found.mends.get(way).ok_or_else(|| bad(format!("way: it has {} mends, from 0", found.mends.len())))?;
        if let Fix::Words { piece } = &by.fix {
            return Err(err(code::REFUSED, format!("the words of {piece} have to be shorter: menus.type writes them")));
        }
        act(app, MenusAction::Mend(front.clone(), by.fix.clone()))?;
        mended.push(json!({"kind": found.kind, "pieces": found.pieces, "by": by.words}));
    } else {
        // One mended may put another right, so they are looked at again.
        let mut done: Vec<Fix> = Vec::new();
        loop {
            let next = faults(app).into_iter().find_map(|c| {
                let by = c.mends.iter().find(|m| !matches!(m.fix, Fix::Words { .. }) && !done.contains(&m.fix))?.clone();
                Some((c, by))
            });
            let Some((found, by)) = next else { break };
            act(app, MenusAction::Mend(front.clone(), by.fix.clone()))?;
            mended.push(json!({"kind": found.kind, "pieces": found.pieces, "by": by.words}));
            done.push(by.fix);
        }
    }
    let left = faults(app).len();
    Ok(json!({"screen": key_of(&front), "mended": mended, "left": left}))
}

fn measured(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let all = pieces(app, &front)?;
    let find = |key: &str, id: &str| all.iter().find(|p| p.id == id).ok_or_else(|| bad(format!("{key}: it has no piece {id:?}")));
    let on = find("piece", p.str("piece")?)?;
    let to = p.opt_str("to")?.map(|id| find("to", id)).transpose()?;
    let gaps: Vec<(measure::Gap, Option<String>)> = match to {
        Some(to) => measure::between(on.at, 0, to.at).into_iter().map(|g| (g, Some(to.id.clone()))).collect(),
        None => app.menus_gaps(&front, &on.id).unwrap_or_default(),
    };
    let to_words = |gap: &measure::Gap, piece: Option<String>| match gap.end {
        measure::End::Piece(_) => piece,
        measure::End::Panel => Some("panel".to_owned()),
        measure::End::Screen => Some("screen".to_owned()),
    };
    let gaps: Vec<Value> = gaps.into_iter().map(|(g, piece)| json!({"side": g.side.key(), "px": g.px, "to": to_words(&g, piece)})).collect();
    let ink = app.menus_inks(&front).and_then(|inks| inks.get(&on.id).copied());
    let lines: Vec<Value> = measure::guides(&front, app.flat_mode(&front)).iter().map(|l| json!({"name": l.name, "down": l.down, "at": l.at})).collect();
    let padding = ink.map(|ink| measure::padding(on.at, ink));
    Ok(json!({"screen": key_of(&front), "piece": on.id, "box": on.at, "ink": ink, "padding": padding, "gaps": gaps, "lines": lines}))
}

fn layers(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let out = out_of(app, p, &front, "layers")?;
    let all = pieces(app, &front)?;
    let nothing = || err(code::FAILED, "it has nothing to draw");
    let stack = app.menus_stack(&front).ok_or_else(nothing)?;
    let apart = app.menus_apart(&front).ok_or_else(nothing)?;
    write(&out, &apart.picture)?;
    let ids = |of: &[usize]| of.iter().map(|n| all[*n].id.as_str()).collect::<Vec<_>>();
    let rows: Vec<Value> = all.iter().enumerate().map(|(n, p)| json!({"piece": p.id, "layer": stack.level[n], "over": ids(&stack.over[n]), "under": ids(&stack.under[n])})).collect();
    let [width, height] = [apart.picture.width, apart.picture.height];
    Ok(json!({"screen": key_of(&front), "layers": stack.sheets, "pieces": rows, "path": out.display().to_string(), "width": width, "height": height}))
}

/// `views`, `parts`, `icons`, or one of them by its name after a colon.
fn kit_ask(app: &mut App, key: &str) -> Result<Ask, RpcError> {
    let (kind, name) = key.split_once(':').map_or((key, None), |(kind, name)| (kind, Some(name)));
    let tab = Tab::ALL.into_iter().find(|t| t.key() == kind).ok_or_else(|| bad(format!("kit: {kind:?} is none of views, parts, icons")))?;
    let there = name.is_none_or(|n| match tab {
        Tab::Views => views::named(n).is_some(),
        Tab::Parts => parts::named(n).is_some() || hud_parts::named(&app.hud_parts(), n).is_some(),
        Tab::Icons => icons::named(n).is_some(),
    });
    if !there {
        return Err(bad(format!("kit: there is no {key:?} (menus.views, menus.parts and menus.icons have them)")));
    }
    Ok(Ask { tab, name: name.map(str::to_owned) })
}

fn view_of(name: &str) -> Result<&'static ViewDef, RpcError> {
    views::named(name).ok_or_else(|| {
        let all: Vec<&str> = views::all().iter().map(|v| v.name).collect();
        bad(format!("view: {name:?} is none of {}", all.join(", ")))
    })
}

/// The `options` of the call, each as words, or none where it is null.
fn asked_options(p: &P) -> Result<Vec<(String, Option<String>)>, RpcError> {
    let Some(given) = p.0.get("options") else { return Ok(Vec::new()) };
    let given = given.as_object().ok_or_else(|| bad("options: an object of options by name".to_owned()))?;
    let words = |(name, value): (&String, &Value)| match value {
        Value::Null => Ok((name.clone(), None)),
        Value::String(words) => Ok((name.clone(), Some(words.clone()))),
        Value::Bool(_) | Value::Number(_) => Ok((name.clone(), Some(value.to_string()))),
        _ => Err(bad(format!("options.{name}: a word, a number, true or false"))),
    };
    given.iter().map(words).collect()
}

/// The `options` of the call as `view` has them.
fn options_of(view: &ViewDef, asked: &[(String, Option<String>)]) -> Result<Options, RpcError> {
    let set = asked.iter().filter_map(|(name, words)| Some((name, words.as_ref()?)));
    set.map(|(name, words)| value_of(view, name, words).map(|value| (name.clone(), value)).map_err(|why| bad(format!("options: {why}")))).collect()
}

fn kit_views(app: &mut App, p: &P) -> Reply {
    let one = p.opt_str("view")?.map(view_of).transpose()?;
    let of = |v: &ViewDef| {
        let options: Vec<Value> = v.options.iter().map(|o| json!({"option": o.name, "name": o.words, "does": o.does, "takes": o.offers(), "standard": o.standard})).collect();
        let needs: Vec<Value> = v.slots.iter().map(|s| json!({"id": s.id, "words": s.words, "needed": s.needed})).collect();
        json!({"view": v.name, "name": v.words, "for": v.meaning, "options": options, "needs": needs, "page": format!("ours:{}", v.page)})
    };
    let Some(view) = one else {
        return Ok(json!({"views": views::all().iter().map(of).collect::<Vec<_>>()}));
    };
    let options = options_of(view, &asked_options(p)?)?;
    let out = p.opt_str("out")?.map_or_else(|| studio_proto::output_dir().join("menus").join(format!("view-{}.png", view.name)), PathBuf::from);
    outside_git(&out)?;
    app.sync_ui_disc();
    if !app.ui_screens.draw_sample(view.name, &options) {
        return Err(err(code::FAILED, "it is still being read from the disc"));
    }
    let drawn = app.ui_screens.sample(view.name, &options).map(|(_, drawn)| drawn.clone());
    let picture = drawn.ok_or_else(|| err(code::FAILED, "it was not drawn"))?.map_err(|why| err(code::REFUSED, why))?;
    write(&out, &picture)?;
    Ok(json!({"views": [of(view)], "path": out.display().to_string(), "width": picture.width, "height": picture.height}))
}

fn kit_icons(app: &mut App, p: &P) -> Reply {
    let fits = p.has("fits") && p.bool("fits")?;
    if p.has("screen") {
        pick(app, p)?;
    }
    let front = app.menus_picked();
    let piece = front.as_ref().and_then(|front| app.piece_picked(front));
    let mut out = Vec::new();
    for icon in icons::find(p.opt_str("find")?.unwrap_or_default()) {
        let to = app.menus_icon_to(front.as_ref(), piece.as_deref(), None, icon);
        if fits && to.is_err() {
            continue;
        }
        out.push(json!({
            "icon": icon.name, "name": icon.words, "group": icon.group, "means": icon.means, "use": icon.use_for, "avoid": icon.avoid,
            "where": icon.place.words(), "sizes": icon.sizes, "instead": icon.instead,
            "goes": to.as_ref().ok().map(IconTo::does), "stays": to.as_ref().err(),
        }));
    }
    Ok(json!({"icons": out}))
}

fn kit_use(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let view = p.opt_str("view")?.map(view_of).transpose()?;
    let asked = asked_options(p)?;
    let icon = p.opt_str("icon")?.map(str::to_owned);
    let part = p.opt_str("part")?.map(str::to_owned);
    let at = corner_of(p)?;
    if view.is_none() && asked.is_empty() && icon.is_none() && part.is_none() {
        return Err(bad("nothing to use: give view, options, part or icon".to_owned()));
    }
    match view {
        Some(view) => edit(app, EditAction::SetView { view: view.name.to_owned(), options: options_of(view, &asked)? })?,
        None => {
            for (name, value) in asked {
                edit(app, EditAction::SetOption { name, value })?;
            }
        }
    }
    if let Some(icon) = icon {
        let piece = p.opt_str("piece")?.map(str::to_owned).or_else(|| app.piece_picked(&front));
        match at {
            Some(at) if part.is_none() => edit(app, EditAction::AddIcon { icon, to: parts::IconTo::Page(at) })?,
            _ => act(app, MenusAction::UseIcon { front: front.clone(), piece, at: None, icon })?,
        }
    }
    if let Some(part) = part {
        match at {
            // What is known of its size is known there.
            Some([x, y]) if matches!(front, Front::Package(_)) => {
                let at = [SIZE[0] * 0.5 + f32::from(x), SIZE[1] * 0.5 - f32::from(y)];
                hud_part_at(app, &front, part, at)?;
            }
            Some(at) => edit(app, EditAction::AddPart { part, at })?,
            None => act(app, MenusAction::UsePart { front: front.clone(), at: None, part })?,
        }
    }
    let doc = match &front {
        Front::Ours(screen) => app.ui_screens.edit.ours.doc(screen).ok(),
        _ => None,
    };
    let (view, options) = doc.map(|doc| (doc.view.clone(), json!(doc.options))).unwrap_or((None, json!({})));
    Ok(json!({"screen": key_of(&front), "view": view, "options": options, "parts": parts_on(app, &front)}))
}

fn edit(app: &mut App, action: EditAction) -> Result<(), RpcError> {
    app.perform(Action::UiEdit(action), false).map(drop).map_err(refused)
}

/// Puts `part` on the HUD `front` with its corner at `at`, in pixels of the
/// picture.
fn hud_part_at(app: &mut App, front: &Front, part: String, at: [f32; 2]) -> Result<(), RpcError> {
    let Front::Package(hud) = front else { return Ok(()) };
    let of = app.hud_parts();
    let of = hud_parts::named(&of, &part).ok_or_else(|| bad(format!("part: there is no {part:?} (menus.parts has them)")))?;
    let size = app.hud_part_size(of).map_err(|why| err(code::REFUSED, why))?.ok_or_else(|| err(code::REFUSED, "the game places it: leave at out"))?;
    act(app, MenusAction::UsePart { front: Front::Package(hud.clone()), at: Some([at[0] + size[0] * 0.5, at[1] + size[1] * 0.5]), part })
}

/// The `at` of the call.
fn corner_of(p: &P) -> Result<Option<[i16; 2]>, RpcError> {
    let Some(at) = p.0.get("at").filter(|at| !at.is_null()) else { return Ok(None) };
    serde_json::from_value(at.clone()).map(Some).map_err(|_| bad("at: [x, y], in pixels from the page's middle, y up".to_owned()))
}

/// The parts and the icons on `front`, as its file has them.
fn parts_on(app: &mut App, front: &Front) -> Value {
    if let Front::Package(hud) = front {
        if app.package_follow(hud).is_err() {
            return json!([]);
        }
        let moved = |u: &hud_parts::Use| u.drift.iter().map(|d| json!({"piece": d.piece, "in": d.mode.label(), "by": d.by})).collect::<Vec<_>>();
        return app.package_huds.uses().iter().map(|u| json!({"id": u.id, "part": u.part, "pieces": u.pieces, "moved": moved(u)})).collect();
    }
    let Front::Ours(screen) = front else { return json!([]) };
    let Ok(doc) = app.ui_screens.edit.ours.doc(screen) else { return json!([]) };
    doc.parts.iter().map(|(id, u)| json!({"id": id, "part": u.part, "icon": u.icon, "at": u.at, "texts": u.texts})).collect()
}

fn part_words(part: &parts::Part) -> Value {
    let pieces: Vec<Value> = part.pieces.iter().map(|(name, w)| json!({"piece": name, "words": w.text})).collect();
    json!({"part": part.name, "name": part.words, "for": part.does, "size": part.size(), "pieces": pieces})
}

fn hud_part_words(part: &hud_parts::Part) -> Value {
    let pieces: Vec<&str> = part.hud.elements.iter().map(|e| e.id).collect();
    json!({"part": part.name, "name": part.words, "for": part.does, "pieces": pieces})
}

/// Where a part goes on a HUD.
fn goes_to(to: &PartTo) -> Value {
    match to {
        PartTo::Page(at) => json!(at),
        PartTo::Hud(None) => json!("game"),
        PartTo::Hud(Some(at)) => json!({"held": at.anchor.map(hud_kit::anchor_name), "full": at.full, "half": at.half, "quarter": at.quarter}),
    }
}

/// [`kit_parts`] with a HUD picked.
fn kit_hud_parts(app: &mut App, p: &P, front: &Front, one: Option<&str>) -> Reply {
    let all = app.hud_parts();
    if let Some(one) = one.filter(|one| hud_parts::named(&all, one).is_none()) {
        let all: Vec<&str> = all.iter().map(|part| part.name.as_str()).collect();
        return Err(bad(format!("part: {one:?} is none of {}", all.join(", "))));
    }
    let mut out = Vec::new();
    for part in all.iter().filter(|part| one.is_none_or(|one| part.name == one)) {
        let to = app.menus_part_to(Some(front), &part.name, None);
        let mut row = hud_part_words(part);
        row["used"] = json!(app.hud_part_uses(&part.name));
        row["goes"] = to.as_ref().map_or(Value::Null, goes_to);
        row["stays"] = json!(to.as_ref().err());
        out.push(row);
    }
    let Some(one) = one else { return Ok(json!({"parts": out})) };
    let path = p.opt_str("out")?.map_or_else(|| studio_proto::output_dir().join("menus").join(format!("hud-part-{one}.png")), PathBuf::from);
    outside_git(&path)?;
    app.draw_hud_part(one);
    let fonts = app.kit_fonts();
    let drawn = app.package_huds.part_picture(one, fonts).cloned();
    let picture = drawn.ok_or_else(|| err(code::FAILED, "it was not drawn"))?.map_err(|why| err(code::REFUSED, why))?;
    write(&path, &picture)?;
    Ok(json!({"parts": out, "path": path.display().to_string(), "width": picture.width, "height": picture.height}))
}

/// [`kit_part`] with a HUD picked.
fn kit_hud_part(app: &mut App, p: &P, front: &Front, hud: &str) -> Reply {
    app.package_follow(hud).map_err(|why| err(code::FAILED, why))?;
    let whole = |app: &App, id: &str| {
        let of = app.package_huds.use_of(id).or_else(|| app.package_huds.uses().iter().find(|u| u.id == id));
        of.map(|u| u.pieces.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>()).ok_or_else(|| bad(format!("{id:?} is of no part of {hud}")))
    };
    let does = |app: &mut App, action: PackageHudAction| app.package_act(hud, action).map_err(|why| err(code::REFUSED, why));
    let mut out = json!({"screen": key_of(front)});
    if let Some(id) = p.opt_str("take")? {
        let ids = whole(app, id)?;
        does(app, PackageHudAction::Delete(ids))?;
    } else if let Some(id) = p.opt_str("copy")? {
        let ids = whole(app, id)?;
        does(app, PackageHudAction::Duplicate(ids))?;
    } else if let Some(id) = p.opt_str("straighten")? {
        let first = whole(app, id)?.swap_remove(0);
        does(app, PackageHudAction::Straighten(first))?;
    } else if p.has("drop") {
        return Err(err(code::REFUSED, "a part of a HUD is a file of content/ui/hud-parts: delete that"));
    } else if let Some(make) = p.0.get("make") {
        let word = |key: &str| make.get(key).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| bad(format!("make.{key}: a word")));
        let (part, words, what) = (word("part")?, word("name")?, word("for")?);
        let ids: Vec<String> = make.get("pieces").cloned().and_then(|v| serde_json::from_value(v).ok()).ok_or_else(|| bad("make.pieces: the names of the pieces in the HUD's file".to_owned()))?;
        let (made, changes) = app.package_part_made(hud, &ids, &part, &words, &what).map_err(|why| err(code::REFUSED, why))?;
        out["made"] = hud_part_words(&made);
        out["changes"] = changes.iter().map(|c| json!({"screen": c.hud, "why": c.after.as_ref().err()})).collect();
        if !(p.has("try") && p.bool("try")?) {
            does(app, PackageHudAction::MakePart { ids, part, words, does: what })?;
        }
    }
    out["parts"] = parts_on(app, front);
    Ok(out)
}

fn kit_parts(app: &mut App, p: &P) -> Reply {
    if p.has("screen") {
        pick(app, p)?;
    }
    let one = p.opt_str("part")?.map(str::to_owned);
    let front = app.menus_picked();
    if let Some(front) = front.as_ref().filter(|front| front.is_hud()) {
        return kit_hud_parts(app, p, front, one.as_deref());
    }
    let mut out = Vec::new();
    for part in parts::all().iter().filter(|part| one.as_ref().is_none_or(|one| part.name == *one)) {
        let to = app.menus_part_to(front.as_ref(), &part.name, None);
        let mut row = part_words(part);
        row["used"] = json!(app.ui_screens.edit.ours.part_uses(&part.name));
        row["goes"] = to.as_ref().map_or(Value::Null, goes_to);
        row["stays"] = json!(to.as_ref().err());
        out.push(row);
    }
    let Some(one) = one else { return Ok(json!({"parts": out})) };
    if out.is_empty() {
        let all: Vec<String> = parts::all().iter().map(|part| part.name.clone()).collect();
        return Err(bad(format!("part: {one:?} is none of {}", all.join(", "))));
    }
    let path = p.opt_str("out")?.map_or_else(|| studio_proto::output_dir().join("menus").join(format!("part-{}.png", one.replace('/', "-"))), PathBuf::from);
    outside_git(&path)?;
    app.sync_ui_disc();
    if !app.ui_screens.draw_part(&one) {
        return Err(err(code::FAILED, "it is still being read from the disc"));
    }
    let key = app.ui_screens.part_key(&one);
    let drawn = app.ui_screens.page(&key).map(|(_, drawn)| drawn.clone());
    let picture = drawn.ok_or_else(|| err(code::FAILED, "it was not drawn"))?.map_err(|why| err(code::REFUSED, why))?;
    write(&path, &picture)?;
    Ok(json!({"parts": out, "path": path.display().to_string(), "width": picture.width, "height": picture.height}))
}

fn kit_part(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let given = ["take", "copy", "straighten", "make", "drop"].into_iter().filter(|key| p.has(key)).count();
    if given > 1 {
        return Err(bad("one of take, copy, straighten, make and drop a call".to_owned()));
    }
    if let Front::Package(hud) = &front {
        return kit_hud_part(app, p, &front, hud);
    }
    if p.has("straighten") {
        return Err(bad("straighten: the parts of a HUD of a package alone have pieces of their own to put back".to_owned()));
    }
    let mut out = json!({"screen": key_of(&front)});
    if let Some(id) = p.opt_str("take")?.map(str::to_owned) {
        edit(app, EditAction::Hide { id })?;
    } else if let Some(id) = p.opt_str("copy")?.map(str::to_owned) {
        edit(app, EditAction::Duplicate { id })?;
    } else if let Some(name) = p.opt_str("drop")?.map(str::to_owned) {
        edit(app, EditAction::DropPart { name })?;
    } else if let Some(make) = p.0.get("make") {
        let word = |key: &str| make.get(key).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| bad(format!("make.{key}: a word")));
        let (name, words) = (word("part")?, word("name")?);
        let ids: Vec<String> = make.get("pieces").cloned().and_then(|v| serde_json::from_value(v).ok()).ok_or_else(|| bad("make.pieces: the ids of the pieces, as ui.widgets has them".to_owned()))?;
        let part = app.menus_part_made(&front, &ids, &name, &words).map_err(|why| err(code::REFUSED, why))?;
        out["made"] = part_words(&part);
        out["changes"] = parts::changes(&part).iter().map(|c| json!({"screen": c.screen, "why": c.after.as_ref().err()})).collect();
        if !(p.has("try") && p.bool("try")?) {
            edit(app, EditAction::MakePart { ids, name, words })?;
        }
    }
    out["parts"] = parts_on(app, &front);
    Ok(out)
}

fn render(app: &mut App, p: &P) -> Reply {
    let front = pick(app, p)?;
    let size = app.menus.size.key().replace(':', "-");
    let out = out_of(app, p, &front, &size)?;
    app.menus_follow_words();
    let seen = match app.menus_seen(&front) {
        Some(Ok(seen)) => seen,
        Some(Err(why)) => return Err(err(code::FAILED, why)),
        None => return Err(err(code::FAILED, "it is still being read from the disc")),
    };
    let of = &seen.picture;
    write(&out, of)?;
    let windows: Vec<Value> = seen.frames.iter().map(|(name, at)| json!({"name": name, "at": at})).collect();
    Ok(json!({"screen": key_of(&front), "path": out.display().to_string(), "width": of.width, "height": of.height, "windows": windows}))
}
