//! The page side of the web build (docs/apps/studio-web/web-editor.md, "How files
//! get in"): the bridge to the page's host, `globalThis.h2rStudioHost`
//! (`web/src/halo2/studio/host.ts`), and the status line over the canvas.
//!
//! The host owns everything that touches the visitor's files: the disc
//! and folder pickers, the disc the site remembers (shared with the game),
//! drops on the canvas, the disc worker that reads the disc where it is,
//! and the download of a patched copy. Studio asks it for things
//! ([`ask`]) and takes what it has for the shell each frame ([`take`]):
//! the disc's maps, and a map's document as the byte ranges the worker's
//! load read, and the parts a picture, a model or a sound needs when one is
//! shown. The disc is never read into this module's memory, which it
//! shares with Dear ImGui's provider on the main thread (the dear-imgui-rs
//! WASM guide, "Runtime model").

use js_sys::{Array, Float32Array, Function, Reflect, Uint8Array};

use body_camera::page::Ask as BodyAsk;
use crate::app::object_light::PreviewLight;
use crate::app::pose_background::Backdrop;
use crate::theme::{self, Theme};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::made::{Built, Own};
use super::shell::{Cut, DiscMap, GameSays, Incoming, Request, Structures, cut_too_big, file_too_big, level_too_big, list_too_big, memory, structures_too_big, too_big};
use super::start::{BodyHeard, FilmAsk, FilmHeard, LiveAsk, LiveHeard};

const THEME_KEY: &str = "h2r.studio.theme";
const BACKDROP_KEY: &str = "h2r.studio.preview-backdrop";
const LIGHT_KEY: &str = "h2r.studio.preview-light";

fn storage_method(name: &str) -> Option<(JsValue, Function)> {
    let window = web_sys::window()?;
    let storage = Reflect::get(window.as_ref(), &JsValue::from_str("localStorage")).ok()?;
    let method = Reflect::get(&storage, &JsValue::from_str(name)).ok()?.dyn_into().ok()?;
    Some((storage, method))
}

/// Read the preference before making the ImGui context. The loading page
/// reads the same key before either WASM module arrives.
pub(super) fn init_theme(system_light: bool) {
    let choice = storage_method("getItem")
        .and_then(|(storage, get)| get.call1(&storage, &JsValue::from_str(THEME_KEY)).ok())
        .and_then(|value| value.as_string())
        .and_then(|key| Theme::parse(&key))
        .unwrap_or(Theme::Dark);
    theme::init_theme(choice, system_light, store_theme);
    show_theme();
}

fn store_theme(choice: Theme) -> Result<(), String> {
    let why = "This browser could not save the theme";
    let (storage, set) = storage_method("setItem").ok_or(why)?;
    set.call2(&storage, &JsValue::from_str(THEME_KEY), &JsValue::from_str(choice.key()))
        .map_err(|_| why.to_owned())?;
    Ok(())
}

/// Keep the tab chrome, canvas surround and any status line in step with
/// the same frame, including a change made by the operating system.
pub(super) fn show_theme() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(root) = doc.document_element() {
        let _ = root.set_attribute("data-theme", if theme::is_light() { "light" } else { "dark" });
    }
    if let Ok(Some(meta)) = doc.query_selector("meta[name=theme-color]") {
        let [r, g, b, _] = theme::clear_colour(false).map(|v| (v * 255.0).round() as u8);
        let _ = meta.set_attribute("content", &format!("#{r:02x}{g:02x}{b:02x}"));
    }
}

pub(super) fn stored_backdrop() -> Option<Backdrop> {
    let (storage, get) = storage_method("getItem")?;
    let value = get.call1(&storage, &JsValue::from_str(BACKDROP_KEY)).ok()?.as_string()?;
    Backdrop::parse(&value)
}

pub(super) fn store_backdrop(backdrop: Backdrop) {
    if let Some((storage, set)) = storage_method("setItem") {
        let _ = set.call2(&storage, &JsValue::from_str(BACKDROP_KEY), &JsValue::from_str(backdrop.id()));
    }
}

pub(super) fn stored_preview_light() -> Option<PreviewLight> {
    let (storage, get) = storage_method("getItem")?;
    let fields = get.call1(&storage, &JsValue::from_str(LIGHT_KEY)).ok()?.as_string()?;
    Some(PreviewLight::from_ini(&format!("[Studio][Preview]\n{fields}")))
}

pub(super) fn store_preview_light(light: &PreviewLight) {
    if let Some((storage, set)) = storage_method("setItem") {
        let _ = set.call2(&storage, &JsValue::from_str(LIGHT_KEY), &JsValue::from_str(&light.ini_fields()));
    }
}

#[wasm_bindgen]
extern "C" {
    /// Everything the host has for the shell since the last call.
    #[wasm_bindgen(catch, js_namespace = h2rStudioHost, js_name = take)]
    fn host_take() -> Result<Array, JsValue>;
    /// One request: its kind, a text argument and a buffer.
    #[wasm_bindgen(catch, js_namespace = h2rStudioHost, js_name = request)]
    fn host_request(kind: &str, text: &str, bytes: Option<Uint8Array>) -> Result<(), JsValue>;
    /// The newest picture of the game that plays, to be closed once it is
    /// copied; null when none came since the last.
    #[wasm_bindgen(catch, js_namespace = h2rStudioHost, js_name = frame)]
    fn host_frame() -> Result<JsValue, JsValue>;
}

fn text(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

fn field(o: &JsValue, name: &str) -> JsValue {
    Reflect::get(o, &JsValue::from_str(name)).unwrap_or(JsValue::UNDEFINED)
}

fn string(o: &JsValue, name: &str) -> String {
    field(o, name).as_string().unwrap_or_default()
}

fn count(o: &JsValue, name: &str) -> usize {
    field(o, name).as_f64().unwrap_or(0.0) as usize
}

/// How much of a step is done, where that is known.
fn share(o: &JsValue) -> Option<f32> {
    field(o, "share").as_f64().map(|share| share as f32)
}

/// The map a build made (`Built`, `web/src/halo2/studio/model.ts`): the page
/// has the map itself, and this its package's other files, one after another
/// in one buffer.
fn built(e: &JsValue) -> Result<Built, String> {
    let bytes = field(e, "bytes").dyn_into::<Uint8Array>().map_err(|_| string(e, "why"))?;
    let list = |name: &str| field(e, name).dyn_into::<Array>().map(|all| all.iter().collect::<Vec<_>>()).unwrap_or_default();
    let words = |name: &str| list(name).iter().filter_map(JsValue::as_string).collect();
    // Refused before it is copied into the shared memory.
    let held = u64::from(bytes.length());
    if let Some(why) = file_too_big("What the build made beside the map", held, memory()) {
        return Err(why);
    }
    let files = parted(&list("files"), &bytes);
    Ok(Built { name: string(e, "name"), notes: words("notes"), files, gone: words("gone"), unkept: field(e, "unkept").as_string() })
}

/// The files that `named` lists (`OwnFile`), which `bytes` has one after
/// another.
fn parted(named: &[JsValue], bytes: &Uint8Array) -> Vec<(String, Vec<u8>)> {
    let mut at = 0;
    let part = |file: &JsValue| {
        let from = at;
        at += count(file, "len") as u32;
        (string(file, "path"), bytes.subarray(from, at).to_vec())
    };
    named.iter().map(part).collect()
}

/// A level's ready-made structures, which the page cut or kept.
fn structures(e: &JsValue, level: &str) -> Result<Structures, String> {
    let bytes = field(e, "bytes").dyn_into::<Uint8Array>().map_err(|_| string(e, "why"))?;
    // Refused before it is copied into the shared memory.
    if let Some(why) = structures_too_big(level, u64::from(bytes.length()), 0, memory()) {
        return Err(why);
    }
    let named = field(e, "files").dyn_into::<Array>().map(|all| all.iter().collect::<Vec<_>>()).unwrap_or_default();
    Ok(Structures { files: parted(&named, &bytes), kept: field(e, "kept").is_truthy(), unkept: field(e, "unkept").as_string() })
}

/// `files` as the host takes them (`OwnFile`), their bytes put after what
/// `bytes` has.
fn named(files: &[(String, Vec<u8>)], bytes: &mut Vec<u8>) -> Vec<serde_json::Value> {
    let files = files.iter().map(|(path, file)| {
        bytes.extend_from_slice(file);
        serde_json::json!({ "path": path, "len": file.len() })
    });
    files.collect()
}

/// The package `own` as the host takes it (`MadeAsk`).
fn package(own: &Own, bytes: &mut Vec<u8>) -> serde_json::Value {
    serde_json::json!({ "name": own.name, "layer": own.layer, "kept": own.kept, "files": named(&own.files, bytes) })
}

/// One event from the host as the shell takes it.
fn incoming(e: &JsValue) -> Option<Incoming> {
    Some(match string(e, "kind").as_str() {
        "reading" => Incoming::Reading(string(e, "name")),
        "readCancelled" => Incoming::ReadCancelled,
        "disc" => {
            let maps = field(e, "maps")
                .dyn_into::<Array>()
                .map(|a| {
                    a.iter()
                        .map(|m| DiscMap {
                            path: string(&m, "path"),
                            name: string(&m, "name"),
                            kind: string(&m, "kind"),
                            scenario: string(&m, "scenario"),
                            bytes: field(&m, "bytes").as_f64().unwrap_or(0.0) as u64,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let fonts = field(e, "fonts").dyn_into::<Array>();
            let fonts = fonts.map(|a| a.iter().map(|f| (string(&f, "name"), field(&f, "bytes").as_f64().unwrap_or(0.0) as u64)).collect()).unwrap_or_default();
            Incoming::Disc { name: string(e, "name"), maps, executable: field(e, "executable").as_f64().unwrap_or(0.0) as u64, fonts }
        }
        "opened" => {
            let file = string(e, "file");
            let ranges = field(e, "ranges").dyn_into::<Uint8Array>().ok()?;
            // Refused before it is copied into the shared memory.
            if let Some(why) = too_big(&file, u64::from(ranges.length())) {
                return Some(Incoming::OpenFailed(why));
            }
            Incoming::Opened { file, ranges: ranges.to_vec(), laid: field(e, "laid").is_truthy() }
        }
        "unlaid" => Incoming::Unlaid { file: string(e, "file"), why: string(e, "why") },
        "scenario" => {
            let file = string(e, "file");
            let files = field(e, "files").dyn_into::<Uint8Array>().ok()?;
            // Refused before it is copied into the shared memory.
            if let Some(why) = level_too_big(&file, u64::from(files.length()), memory()) {
                return Some(Incoming::OpenFailed(why));
            }
            Incoming::Scenario { file, files: files.to_vec() }
        }
        "bytes" => {
            let got = match field(e, "files").dyn_into::<Uint8Array>() {
                Ok(files) => Ok(files.to_vec()),
                Err(_) => Err(string(e, "why")),
            };
            Incoming::Bytes { id: field(e, "id").as_f64().unwrap_or(0.0) as u32, got }
        }
        "saved" => Incoming::Saved { name: string(e, "name"), bytes: field(e, "bytes").as_f64().unwrap_or(0.0) as u64 },
        "patched" => {
            let got = match field(e, "patch").dyn_into::<Uint8Array>() {
                Ok(patch) => Ok((string(e, "sha256"), patch.to_vec())),
                Err(_) => Err(string(e, "why")),
            };
            Incoming::Patched { file: string(e, "file"), got }
        }
        "summed" => {
            let got = match string(e, "sha256") {
                sum if sum.is_empty() => Err(string(e, "why")),
                sum => Ok(sum),
            };
            Incoming::Summed { file: string(e, "file"), got }
        }
        "cutting" => Incoming::Cutting { level: string(e, "level"), doing: string(e, "doing"), done: count(e, "done"), of: count(e, "of") },
        "cut" => {
            let level = string(e, "level");
            let got = match field(e, "bytes").dyn_into::<Uint8Array>() {
                // Refused before it is copied into the shared memory.
                Ok(bytes) => match cut_too_big(&level, u64::from(bytes.length()), memory()) {
                    Some(why) => Err(why),
                    None => Ok(Cut { bytes: bytes.to_vec(), kept: field(e, "kept").is_truthy(), unkept: field(e, "unkept").as_string() }),
                },
                Err(_) => Err(string(e, "why")),
            };
            Incoming::Cut { level, got }
        }
        "structuresCutting" => Incoming::StructuresCutting { level: string(e, "level"), doing: string(e, "doing"), done: count(e, "done"), of: count(e, "of") },
        "structuresCut" => {
            let level = string(e, "level");
            let got = structures(e, &level);
            Incoming::StructuresCut { level, got }
        }
        "listing" => Incoming::Listing { map: string(e, "map"), done: count(e, "done"), of: count(e, "of") },
        "listed" => {
            let bytes = field(e, "bytes").dyn_into::<Uint8Array>().ok()?;
            // Refused before it is copied into the shared memory.
            let got = match list_too_big(u64::from(bytes.length()), memory()) {
                Some(why) => Err(why),
                None => Ok(bytes.to_vec()),
            };
            Incoming::Listed { map: string(e, "map"), got }
        }
        "lists" => {
            let failed = field(e, "failed").dyn_into::<Array>();
            Incoming::Lists {
                missing: count(e, "missing"),
                of: count(e, "of"),
                failed: failed.map(|a| a.iter().filter_map(|why| why.as_string()).collect()).unwrap_or_default(),
                unkept: field(e, "unkept").as_string(),
            }
        }
        "valuesReading" => Incoming::ValuesReading { map: string(e, "map"), done: count(e, "done"), of: count(e, "of") },
        "valuesFound" => Incoming::ValuesFound(string(e, "found")),
        "valuesDone" => Incoming::ValuesDone(field(e, "why").as_string()),
        "palettesReading" => Incoming::PalettesReading { map: string(e, "map"), done: count(e, "done"), of: count(e, "of") },
        "palettes" => {
            let got = match field(e, "catalogue").dyn_into::<Uint8Array>() {
                Ok(bytes) => {
                    let problems = field(e, "problems").dyn_into::<Array>();
                    let problems = problems.map(|a| a.iter().filter_map(|why| why.as_string()).collect()).unwrap_or_default();
                    // Refused before it is copied into the shared memory.
                    list_too_big(u64::from(bytes.length()), memory()).map_or_else(|| Ok((bytes.to_vec(), problems)), Err)
                }
                Err(_) => Err(string(e, "why")),
            };
            Incoming::Palettes { got, unkept: field(e, "unkept").as_string() }
        }
        "picture" => {
            let got = match field(e, "pixels").dyn_into::<Uint8Array>() {
                Ok(pixels) => {
                    let [width, height] = ["width", "height"].map(|side| count(e, side) as u32);
                    Ok(tag_pictures::Picture { width, height, rgba: pixels.to_vec() })
                }
                Err(_) => Err(string(e, "why")),
            };
            Incoming::Picture { id: string(e, "id"), got }
        }
        "building" => Incoming::Building { doing: string(e, "doing"), done: count(e, "done"), of: count(e, "of") },
        "built" => Incoming::Built(built(e)),
        "packing" => Incoming::Packing { doing: string(e, "doing"), done: count(e, "done"), of: count(e, "of") },
        "packed" => Incoming::Packed(match field(e, "rows").as_string() {
            Some(rows) => serde_json::from_str(&rows).map_err(|e| e.to_string()),
            None => Err(string(e, "why")),
        }),
        "film" => Incoming::Film(match string(e, "state").as_str() {
            "ready" => FilmHeard::Ready,
            "took" => FilmHeard::Took(count(e, "n") as u64),
            "done" => FilmHeard::Done { name: string(e, "name"), bytes: field(e, "bytes").as_f64().unwrap_or(0.0) as u64 },
            _ => FilmHeard::Failed(string(e, "why")),
        }),
        "body" => {
            let turn = count(e, "turn") as u32;
            Incoming::Body(match string(e, "state").as_str() {
                "cameras" => BodyHeard::Cameras(string(e, "list")),
                "picked" => BodyHeard::Picked(string(e, "name")),
                "seen" => BodyHeard::Seen {
                    turn,
                    time: field(e, "time").as_f64().unwrap_or(0.0),
                    picture: body_camera::Picture { width: count(e, "width") as u32, height: count(e, "height") as u32, rgba: field(e, "pixels").dyn_into::<Uint8Array>().ok()?.to_vec() },
                    person: field(e, "points").dyn_into::<Float32Array>().ok().map(|points| points.to_vec()),
                },
                "ended" => BodyHeard::Ended(turn),
                _ => BodyHeard::Failed { turn, why: string(e, "why") },
            })
        }
        "live" => {
            let turn = count(e, "turn") as u32;
            Incoming::Live(match string(e, "state").as_str() {
                "answer" => LiveHeard::Answer {
                    turn,
                    json: string(e, "json"),
                    bytes: field(e, "bytes").dyn_into::<Uint8Array>().map(|bytes| bytes.to_vec()).unwrap_or_default(),
                },
                "sent" => LiveHeard::Sent { turn, n: count(e, "n") },
                "changed" => LiveHeard::Changed,
                _ => LiveHeard::Failed { turn, why: string(e, "why") },
            })
        }
        "structureExported" => {
            let notes = field(e, "notes").dyn_into::<Array>()
                .map(|notes| notes.iter().filter_map(|line| line.as_string()).collect())
                .unwrap_or_default();
            Incoming::StructureExported { name: string(e, "name"), notes }
        }
        "makingXbox" => Incoming::MakingXbox { doing: string(e, "doing"), done: count(e, "done"), of: count(e, "of") },
        "madeXbox" => Incoming::MadeXbox(match field(e, "check").as_string() {
            Some(check) => serde_json::from_str(&check).map(|check| (check, field(e, "ofDisc").is_truthy())).map_err(|e| e.to_string()),
            None => Err(string(e, "why")),
        }),
        kind @ ("file" | "dropped" | "levelMesh") => {
            let name = string(e, "name");
            let bytes = field(e, "bytes").dyn_into::<Uint8Array>().ok()?;
            // Refused before it is copied into the shared memory.
            if let Some(why) = file_too_big(&name, u64::from(bytes.length()), memory()) {
                return Some(Incoming::Failed(why));
            }
            let bytes = bytes.to_vec();
            match kind {
                "file" => Incoming::File { name, bytes },
                "levelMesh" => Incoming::LevelMesh { name, bytes },
                _ => Incoming::Dropped { name, bytes },
            }
        }
        "remembered" => Incoming::Remembered(field(e, "name").as_string()),
        "discNote" => Incoming::DiscNote(string(e, "text")),
        "others" => match serde_json::from_str(&string(e, "data")) {
            Ok(told) => Incoming::Others(told),
            Err(why) => Incoming::Failed(format!("The levels of Halo and Halo 3 are not listed: {why}")),
        },
        "discStorage" => Incoming::DiscStorage(serde_json::from_str(&string(e, "data")).ok()?),
        "kept" => Incoming::Kept { path: string(e, "path"), bytes: field(e, "bytes").dyn_into::<Uint8Array>().ok()?.to_vec() },
        "forgeFile" => Incoming::ForgeFile { path: string(e, "path"), bytes: field(e, "bytes").dyn_into::<Uint8Array>().ok().map(|bytes| bytes.to_vec()) },
        "playReady" => Incoming::Game(GameSays::Ready { state: string(e, "state"), words: string(e, "words"), share: share(e) }),
        "playStep" => Incoming::Game(GameSays::Step { words: string(e, "words"), share: share(e) }),
        "playNote" => Incoming::Game(GameSays::Note(string(e, "text"))),
        "playStarted" => Incoming::Game(GameSays::Started),
        "playEnded" => Incoming::Game(GameSays::Ended(field(e, "why").as_string())),
        "playFocus" => Incoming::Game(GameSays::Focus(field(e, "on").is_truthy())),
        "playKey" => Incoming::Game(GameSays::Key { key: string(e, "key"), shift: field(e, "shift").is_truthy() }),
        "playAnswer" => Incoming::Game(GameSays::Answer { id: count(e, "id") as u32, got: field(e, "result").as_string().ok_or_else(|| string(e, "why")) }),
        "startupFinished" => Incoming::StartupFinished,
        "openFailed" => Incoming::OpenFailed(string(e, "why")),
        "failed" => Incoming::Failed(string(e, "why")),
        _ => return None,
    })
}

/// Everything the host has handed in since the last call.
pub fn take() -> Vec<Incoming> {
    match host_take() {
        Ok(events) => events.iter().filter_map(|e| incoming(&e)).collect(),
        Err(e) => vec![Incoming::Failed(format!("the page's host: {}", text(e)))],
    }
}

/// The newest picture of the game that plays in the page, if one came since
/// the last.
pub fn game_frame() -> Option<web_sys::ImageBitmap> {
    host_frame().ok()?.dyn_into().ok()
}

/// Hand `request` to the host, or go to another page. A failure comes
/// back as the shell's next [`Incoming::Failed`].
pub fn ask(request: Request) -> Option<Incoming> {
    let sent = match request {
        Request::PickDisc => host_request("pickDisc", "", None),
        Request::PickFolder => host_request("pickFolder", "", None),
        Request::PickMap => host_request("pickMap", "", None),
        Request::ContinueLast => host_request("continue", "", None),
        Request::DiscStorage(kind) => host_request(kind, "", None),
        Request::DiscIso(path) => host_request("selectDiscIso", &path, None),
        Request::OpenMap { path, lay, own } => {
            let (sum, mut bytes) = lay.map(|l| (l.sha256, l.patch)).unzip();
            let patch = bytes.as_ref().map_or(0, Vec::len);
            let made = own.map(|own| package(&own, bytes.get_or_insert_default()));
            let ask = serde_json::json!({ "path": path, "sha256": sum, "patch": patch, "made": made });
            host_request("openMap", &ask.to_string(), bytes.map(|b| Uint8Array::from(&b[..])))
        }
        Request::Build { ask, own, mesh, structures } => {
            let mut bytes = Vec::new();
            let own = own.map(|own| package(&own, &mut bytes));
            // It is JSON already, for the worker to read.
            let mesh = mesh.map(|(name, source)| {
                bytes.extend(source);
                name
            });
            let text = format!(r#"{{"ask":{ask},"own":{},"mesh":{},"structures":{}}}"#, serde_json::json!(own), serde_json::json!(mesh), serde_json::json!(structures));
            host_request("build", &text, Some(Uint8Array::from(&bytes[..])))
        }
        Request::StopBuild => host_request("stopBuild", "", None),
        Request::Pack { ask, files } => {
            let mut bytes = Vec::new();
            let files = serde_json::json!(named(&files, &mut bytes));
            host_request("pack", &format!(r#"{{"ask":{ask},"files":{files}}}"#), Some(Uint8Array::from(&bytes[..])))
        }
        Request::StopPack => host_request("stopPack", "", None),
        Request::PackedLevel(map) => host_request("packedLevel", &map, None),
        Request::Xbox { ask, own, files } => {
            let mut bytes = Vec::new();
            let own = own.map(|own| package(&own, &mut bytes));
            let files = named(&files, &mut bytes);
            let text = format!(r#"{{"ask":{ask},"own":{},"files":{}}}"#, serde_json::json!(own), serde_json::json!(files));
            host_request("xbox", &text, Some(Uint8Array::from(&bytes[..])))
        }
        Request::StopXbox => host_request("stopXbox", "", None),
        Request::SaveXbox(name) => host_request("saveXbox", &name, None),
        Request::ForgetMade(name, kept) => host_request("forgetMade", &serde_json::json!({ "name": name, "kept": kept }).to_string(), None),
        Request::Live(LiveAsk { turn, ask, bytes }) => host_request("live", &format!("{turn} {ask}"), Some(Uint8Array::from(&bytes[..]))),
        Request::SignIn => host_request("signIn", "", None),
        Request::Body(ask) => match ask {
            BodyAsk::Cameras => host_request("bodyCameras", "", None),
            BodyAsk::Pick => host_request("bodyPick", "", None),
            BodyAsk::Start { turn, from: body_camera::From::Camera(id) } => host_request("bodyStart", &serde_json::json!({ "turn": turn, "camera": id }).to_string(), None),
            BodyAsk::Start { turn, from: body_camera::From::File(name) } => host_request("bodyStart", &serde_json::json!({ "turn": turn, "video": name }).to_string(), None),
            BodyAsk::Took => host_request("bodyTook", "", None),
            BodyAsk::Stop => host_request("bodyStop", "", None),
        },
        Request::Film(ask) => match ask {
            FilmAsk::Start { ask, sound } => host_request("filmStart", &ask, sound.map(|s| Uint8Array::from(&s[..]))),
            FilmAsk::Frame { n, pixels } => host_request("filmFrame", &n.to_string(), Some(Uint8Array::from(&pixels[..]))),
            FilmAsk::End => host_request("filmEnd", "", None),
            FilmAsk::Stop => host_request("filmStop", "", None),
            FilmAsk::Play(name) => host_request("filmPlay", &name, None),
            FilmAsk::Download(name) => host_request("filmDownload", &name, None),
        },
        Request::StopRead => host_request("stopRead", "", None),
        Request::OpenScenario => host_request("openScenario", "", None),
        Request::ReadBytes(ask) => host_request("readBytes", &ask.json(), None),
        Request::ReadNames(ask) => host_request("readNames", &ask.json(), None),
        Request::Save { name, patches } => host_request("save", &name, Some(Uint8Array::from(&patches[..]))),
        Request::Patch { text, changes } => host_request("patch", &text, Some(Uint8Array::from(&changes[..]))),
        Request::Sum => host_request("sum", "", None),
        Request::PickMaterial => host_request("pickMaterial", "", None),
        Request::PickPicture => host_request("pickPicture", "", None),
        Request::PickScript => host_request("pickScript", "", None),
        Request::PickSound => host_request("pickSound", "", None),
        Request::PickClip => host_request("pickText", ".glb,.gltf,.jma", None),
        Request::PickMesh => host_request("pickMesh", "", None),
        Request::PickLevelMesh => host_request("pickLevelMesh", "", None),
        Request::ExportStructure { file, lay, from_disc } => {
            let (sum, patch) = lay.map(|lay| (lay.sha256, lay.patch)).unzip();
            let ask = serde_json::json!({ "file": file, "sha256": sum, "fromDisc": from_disc });
            host_request("exportStructure", &ask.to_string(), patch.map(|p| Uint8Array::from(&p[..])))
        }
        Request::PickText(ends) => host_request("pickText", ends, None),
        Request::PickPackage => host_request("pickPackage", "", None),
        Request::Cut(level) => host_request("cut", &level, None),
        Request::StopCut => host_request("stopCut", "", None),
        Request::Structures(level) => host_request("structures", &level, None),
        Request::KeptStructures(levels) => host_request("keptStructures", &serde_json::json!(levels).to_string(), None),
        Request::StopStructures => host_request("stopStructures", "", None),
        Request::Lists { read } => host_request("lists", if read { "read" } else { "" }, None),
        Request::StopLists => host_request("stopLists", "", None),
        Request::Palettes(how) => host_request("palettes", how, None),
        Request::StopPalettes => host_request("stopPalettes", "", None),
        Request::Pictures(asks) => host_request("pictures", &asks, None),
        Request::Values(asked) => host_request("values", &asked, None),
        Request::StopValues => host_request("stopValues", "", None),
        Request::PickOther(game) => host_request("otherDisc", game.id(), None),
        Request::PickOtherFolder => host_request("otherCollection", "", None),
        Request::ForgetOther(game) => host_request("forgetOther", game.id(), None),
        Request::Convert { game, levels } => host_request("convert", &serde_json::json!({ "game": game.id(), "levels": levels }).to_string(), None),
        Request::StopConvert => host_request("stopConvert", "", None),
        Request::Download { name, bytes } => host_request("download", &name, Some(Uint8Array::from(&bytes[..]))),
        Request::Keep { path, bytes: Some(bytes) } => host_request("keep", &path, Some(Uint8Array::from(&bytes[..]))),
        Request::Keep { path, bytes: None } => host_request("drop", &path, None),
        Request::Workspace(bytes) => host_request("workspace", "", Some(Uint8Array::from(&bytes[..]))),
        Request::WorkspaceRestored => host_request("workspaceRestored", "", None),
        Request::BeforeLeaving(ask) => host_request("beforeLeaving", if ask { "true" } else { "false" }, None),
        Request::Play { ask, patches } => host_request("play", &ask, Some(Uint8Array::from(&patches[..]))),
        Request::Game(kind, text) => host_request(kind, &text, None),
        Request::Navigate(href) => {
            navigate(&href);
            Ok(())
        }
    };
    sent.err().map(|e| Incoming::Failed(format!("the page's host: {}", text(e))))
}

pub fn workspace_crashed() {
    let _ = host_request("workspaceCrashed", "", None);
}

/// Make the page's `performance.now()` and `Date.now()` the host clock
/// (`timeline::host_clock`), which the documents time and stamp with.
pub fn install_clock() {
    timeline::host_clock::install(timeline::host_clock::Source {
        monotonic_ns: || {
            let ms = web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now());
            (ms * 1e6) as u64
        },
        wall_unix_ns: || (js_sys::Date::now() * 1e6) as u64,
    });
}

/// Make the page's `crypto.getRandomValues` where random bytes come from
/// (`host_shell::random`): what a new package's folder is named by.
pub fn install_random() {
    host_shell::lend_random(|into| {
        let bytes = Uint8Array::new_with_length(into.len() as u32);
        let filled = (|| {
            let crypto = Reflect::get(&js_sys::global(), &"crypto".into()).ok()?;
            let fill: Function = Reflect::get(&crypto, &"getRandomValues".into()).ok()?.dyn_into().ok()?;
            fill.call1(&crypto, &bytes).ok()
        })();
        if filled.is_some() {
            bytes.copy_to(into);
        }
        filled.is_some()
    });
}

/// Show the startup or restore progress, or uncover the canvas.
pub fn status(message: Option<&str>) {
    start_view(message, None);
}

/// Keep technical errors behind the recovery action.
pub fn start_failed(detail: &str) {
    start_view(Some("The editor could not open."), Some(detail));
}

fn start_view(message: Option<&str>, detail: Option<&str>) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(status) = doc.get_element_by_id("studio-status")
        && status.text_content().as_deref().filter(|s| !s.is_empty()) != message
    {
        status.set_text_content(message);
    }
    if let Some(text) = doc.get_element_by_id("studio-detail")
        && text.text_content().as_deref().filter(|s| !s.is_empty()) != detail
    {
        text.set_text_content(detail);
    }
    for (id, hidden) in [
        ("studio-start", message.is_none()),
        ("studio-progress", detail.is_some()),
        ("studio-recovery", detail.is_none()),
    ] {
        if let Some(element) = doc.get_element_by_id(id) {
            let _ = if hidden { element.set_attribute("hidden", "") } else { element.remove_attribute("hidden") };
        }
    }
}

/// Go to another page of the site, relative to /ick.
pub fn navigate(href: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_href(href);
    }
}
