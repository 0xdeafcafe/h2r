//! The content stage on Studio's own game (docs/apps/studio/content-stage.md,
//! "The game is a separate process", "The agent flow"): the checks before
//! anything is built or started, the own game's start on the stage's
//! package, and what `stage.open`, `stage.shoot` and `stage.listen` do
//! over a game link: load the map and wait for gameplay, shoot a bay from
//! each of the layout's cameras (and the player's own view) in both
//! lightings, and meter a host cue. `stage.run`'s checks are
//! `api/stage_checks.rs`.
//!
//! The calls go through [`Link`], so tests answer them with an invented
//! game (`play::testing::StageGame`); [`connect`] gives a real one over the
//! own game's socket. The API half is `api/stage.rs`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_proto::{CallError, Client, Endpoint, method};
use agent_proto_render::ViewParams;
use content_kit::stage::layout::Camera;
use content_kit::stage::{Layout, Player};
use serde_json::{Value, json};

use super::engine::{Lighting, lighting_params};
use super::{Play, launch};
use crate::App;
use crate::app::subject::{STAGE_BAY, STAGE_MAP};

/// The map tick no shot is taken before: the stage has settled by then,
/// and nothing in it moves (docs/apps/studio/content-stage.md,
/// "Determinism and references").
pub const SHOT_TICK: u64 = 90;
/// The lightings every shot is taken in.
pub const LIGHTINGS: [Lighting; 2] = Lighting::ALL;
/// Ticks the game runs under a lighting before it is shot in it.
const LIGHT_TICKS: u64 = 30;
/// The setting a lighting is put on the game with ([`lighting_params`]).
const LIGHTING_KEY: &str = "graphics.lighting";
const SETTINGS_LIST: &str = "settings.list";
const SETTINGS_SET: &str = "settings.set";
/// Ticks of gameplay to let pass after the load before the stage is open.
const SETTLE_TICKS: u64 = 30;

/// One call of the game, as the agent socket answers it.
pub trait Link {
    /// `method` with `params`; the error carries the method and the game's
    /// words.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String>;
}

impl Link for Client {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        Client::call(self, method, params).map_err(|e| match e {
            CallError::Rpc(e) => format!("{method}: {}", e.message),
            e => format!("{method}: {e}"),
        })
    }
}

/// A connection to the own game's socket.
pub fn connect(endpoint: &Endpoint) -> Result<Client, String> {
    let client = Client::connect_with_timeout(endpoint, Some(Duration::from_secs(5)))
        .map_err(|e| format!("connecting to the own game at {endpoint}: {e}"))?;
    client
        .set_timeout(Some(Duration::from_secs(60)))
        .map_err(|e| format!("{endpoint}: {e}"))?;
    Ok(client)
}

/// Why the stage is not opened before anything is built or started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The data root is inside a Git checkout: a build writes the disc's
    /// content there.
    GitData(PathBuf),
    /// No disc to read the player's size, the globals and the shader
    /// templates from.
    NoDisc,
    /// No `h2` to start the game with. Studio never builds an image.
    NoImage,
}

impl Refusal {
    /// The name `stage.status` gives it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::GitData(_) => "git-data-root",
            Self::NoDisc => "no-disc",
            Self::NoImage => "no-image",
        }
    }

    pub fn why(&self) -> String {
        match self {
            Self::GitData(repo) => format!(
                "the data root is inside the Git checkout {}: the stage's map and shots are made from your disc and stay out of repositories; point the data root elsewhere",
                repo.display()
            ),
            Self::NoDisc => "no disc: the stage reads the player's size and the shader templates from it (open the image or its extracted maps, or set H2_DISC)".to_owned(),
            Self::NoImage => "no h2 image to start the stage's game with: build it beside the editor, install it, or name it under Advanced in the Game panel (ick never builds one)".to_owned(),
        }
    }
}

/// What the stage needs on this machine.
#[derive(Clone, Debug)]
pub struct Preflight {
    pub disc: Option<PathBuf>,
    pub image: Option<PathBuf>,
    pub data: PathBuf,
}

impl Preflight {
    /// What this editor has: the open source's disc, else the default
    /// disc, the `h2` binary (`h2_path` is the Game panel's Advanced
    /// field, empty for none) and the data root.
    pub fn here(app: &App, h2_path: &str) -> Self {
        Self {
            disc: app
                .source()
                .and_then(launch::source_disc)
                .or_else(|| editor_core::default_disc(None)),
            image: launch::find_h2(Some(Path::new(h2_path.trim()))),
            data: app.data_root(),
        }
    }

    pub fn check(&self) -> Result<(), Refusal> {
        if let Some(repo) = crate::app::ui_screens::git_checkout(&self.data) {
            return Err(Refusal::GitData(repo));
        }
        if self.disc.is_none() {
            return Err(Refusal::NoDisc);
        }
        if self.image.is_none() {
            return Err(Refusal::NoImage);
        }
        Ok(())
    }
}

/// The shipped layout, read with a stand-in player: the bays and cameras
/// do not depend on the player's size.
pub fn layout() -> Result<Layout, String> {
    Layout::builtin(Player { height: 0.7, radius: 0.2 }).map_err(|e| e.to_string())
}

/// The bay's cameras called `names`, in the order asked; all of them when
/// `names` is empty.
pub fn cameras(layout: &Layout, bay: &str, names: &[String]) -> Result<Vec<Camera>, String> {
    let b = layout
        .bays
        .iter()
        .find(|b| b.name == bay)
        .ok_or_else(|| {
            let have: Vec<&str> = layout.bays.iter().map(|b| b.name.as_str()).collect();
            format!("no bay named {bay} (the stage has {})", have.join(", "))
        })?;
    if names.is_empty() {
        return Ok(b.cameras.clone());
    }
    names
        .iter()
        .map(|n| {
            b.cameras.iter().find(|c| &c.name == n).cloned().ok_or_else(|| {
                let have: Vec<&str> = b.cameras.iter().map(|c| c.name.as_str()).collect();
                format!("bay {bay} has no shot {n} (it has {})", have.join(", "))
            })
        })
        .collect()
}

/// The map the game has loaded, by name.
pub fn loaded(game: &mut dyn Link) -> Result<Option<String>, String> {
    let status = game.call(method::STATUS, Value::Null)?;
    Ok(status["at"]["map"]
        .as_str()
        .or_else(|| status["map"].as_str())
        .map(str::to_owned))
}

/// Whether `name` is the stage.
pub fn is_stage(name: &str) -> bool {
    name.eq_ignore_ascii_case(STAGE_MAP)
}

/// `stage.open`'s game half: load the built package by its id, wait for
/// gameplay on it, and say where the subject stands in `bay`.
pub fn open(game: &mut dyn Link, map_id: &str, bay: &str) -> Result<Value, String> {
    let place = content_kit::stage::subject_place(bay).map_err(|e| e.to_string())?;
    let loaded = game.call(method::MAPS_LOAD, json!({ "map_id": map_id }))?;
    let name = loaded["map"]["path"]
        .as_str()
        .and_then(|p| Path::new(p).file_stem())
        .and_then(|s| s.to_str())
        .map(str::to_owned)
        .ok_or("maps.load answered no map path")?;
    let waited = game.call(
        method::WAIT,
        json!({
            "until": {"phase": "gameplay", "map": name, "map_ticks": SETTLE_TICKS},
            "timeout_ms": 60_000,
        }),
    )?;
    Ok(json!({
        "map": name,
        "activation": waited["at"]["activation"],
        "bay": place.bay,
        "subject": {
            "pad": place.point,
            "yaw": place.facing.to_degrees(),
        },
    }))
}

/// The object groups content is named by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Weapon,
    Vehicle,
    Scenery,
    Biped,
}

impl Group {
    /// `weapon` or `weap`, `vehicle`, `scenery`, `biped` (and the tag
    /// groups' four letters).
    pub fn parse(word: &str) -> Result<Self, String> {
        Ok(match word.to_ascii_lowercase().as_str() {
            "weapon" | "weap" => Self::Weapon,
            "vehicle" | "vehi" => Self::Vehicle,
            "scenery" | "scen" => Self::Scenery,
            "biped" | "bipd" => Self::Biped,
            other => {
                return Err(format!(
                    "group: weapon, vehicle, scenery or biped (not {other:?})"
                ));
            }
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Vehicle => "vehicle",
            Self::Scenery => "scenery",
            Self::Biped => "biped",
        }
    }

    /// The tag group's four letters, as `edit.tags` and `sim.spawn` take it.
    pub fn fourcc(self) -> &'static str {
        match self {
            Self::Weapon => "weap",
            Self::Vehicle => "vehi",
            Self::Scenery => "scen",
            Self::Biped => "bipd",
        }
    }
}

/// One thing to stand on the subject pad: an object tag by its path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub group: Group,
    /// The tag's path (`objects\weapons\...`), `\` or `/`.
    pub tag: String,
}

impl Item {
    /// The tag's path with `\`, case folded.
    fn key(&self) -> String {
        self.tag.replace('/', "\\").to_ascii_lowercase()
    }

    /// A name for the item that is safe in a file name
    /// (`weapon-pogo_unsc`).
    pub fn name(&self) -> String {
        let last = self.tag.rsplit(['\\', '/']).next().unwrap_or_default();
        let last: String = last
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        format!("{}-{last}", self.group.word())
    }
}

/// The items a kit puts on the pad: the Pogo Stick's first look. A kit
/// that is not listed here is built into the map and places nothing.
pub fn kit_items(kit: &str) -> Vec<Item> {
    match kit {
        "pogo" => vec![Item {
            group: Group::Weapon,
            tag: content_kit::Style::Unsc.tag_path(),
        }],
        _ => Vec::new(),
    }
}

/// Why content was not placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceError {
    /// The loaded map has no such tag (`REFUSED`).
    Missing(String),
    /// The game refused a call, or the bay is unknown (`FAILED`).
    Failed(String),
}

impl PlaceError {
    pub fn why(&self) -> &str {
        match self {
            Self::Missing(why) | Self::Failed(why) => why,
        }
    }
}

impl From<String> for PlaceError {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// An item on the pad, as the game answered it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub item: Item,
    /// The tag as the game names it.
    pub tag: String,
    /// The object `sim.spawn` made.
    pub object: Option<String>,
    /// Where it was made.
    pub point: [f32; 3],
    /// A world query finds it at the pad.
    pub in_world: bool,
    /// For a weapon: whether the player holds the one `sim.give` made.
    pub held: Option<bool>,
}

impl Placed {
    pub fn json(&self) -> Value {
        json!({
            "item": self.item.name(),
            "group": self.item.group.word(),
            "tag": self.tag,
            "object": self.object,
            "point": self.point,
            "in_world": self.in_world,
            "held": self.held,
        })
    }
}

/// How far from the pad an object still counts as standing on it.
const PAD_REACH: f64 = 2.0;

/// `stage.open`'s content half: stand each of `items` on the subject pad
/// of `bay`. The place is the subject's (`app::subject::place` for the
/// stage scene, the spawn spelled by `play::subject::spawn_params`), so
/// the editor's subject and the stage's content stand the same way. A
/// weapon is also given to the player (`sim.give`), for the first-person
/// shot. The tag is looked for in the loaded map first (`edit.tags`), so a
/// missing one is named before anything is spawned.
pub fn place(game: &mut dyn Link, items: &[Item], bay: &str) -> Result<Vec<Placed>, PlaceError> {
    use crate::app::kinds::Subject;
    use crate::app::subject::{Scene, place as place_of};

    let scene = Scene::stage_in(bay)?;
    let at = place_of(Subject::Placement, &scene);
    let (Some(pad), yaw) = (at.at, at.yaw) else {
        return Err(PlaceError::Failed(format!("bay {bay}: the stage has no pad for a subject")));
    };
    let pos = [pad[0], pad[1], pad[2] + crate::play::LIFT];
    let mut placed = Vec::new();
    for item in items {
        let group = item.group.fourcc();
        let found = game.call(
            "edit.tags",
            json!({"group": group, "name": item.tag.replace('/', "\\"), "limit": 50}),
        )?;
        let name = found["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["name"].as_str())
            .find(|n| n.replace('/', "\\").to_ascii_lowercase() == item.key())
            .map(str::to_owned)
            .ok_or_else(|| {
                PlaceError::Missing(format!(
                    "no {} tag named {} in the stage's map: name its path as `edit.tags {{group: {group}}}` lists it, or add the kit that holds it",
                    item.group.word(),
                    item.tag
                ))
            })?;
        let tag = format!("{group}:{name}");
        let made = game.call("sim.spawn", super::subject::spawn_params(tag.clone(), pos, yaw))?;
        let object = made["object"].as_str().map(str::to_owned);
        let near = game.call(
            "world.query",
            json!({
                "tag": name,
                "near": {"point": pos, "radius": PAD_REACH},
                "fields": ["pos", "tag_name"],
                "limit": 5,
            }),
        )?;
        let in_world = near["total"]
            .as_u64()
            .unwrap_or_else(|| near["objects"].as_array().map_or(0, |o| o.len() as u64))
            > 0;
        let held = if item.group == Group::Weapon {
            let given = game.call("sim.give", json!({"player": "player.0", "weapon": tag}))?;
            Some(given["held"].as_bool().unwrap_or(false))
        } else {
            None
        };
        placed.push(Placed { item: item.clone(), tag: name, object, point: pos, in_world, held });
    }
    Ok(placed)
}

/// Where and what `stage.shoot` shoots.
#[derive(Clone, Debug)]
pub struct Plan {
    pub bay: String,
    pub cameras: Vec<Camera>,
    /// The directory the PNGs are copied to.
    pub out: PathBuf,
    /// Also take `first`: the player's own view with the HUD, the camera
    /// released.
    pub first: bool,
}

/// The name of the player's own view among the shots.
pub const FIRST_SHOT: &str = "first";

/// The game's tick an answer was given at.
pub(super) fn tick_of(v: &Value) -> Option<u64> {
    v["at"]["tick"].as_u64().or_else(|| v["tick"].as_u64())
}

fn png_size(path: &Path) -> Option<[u32; 2]> {
    use std::io::Read;
    let mut head = [0u8; 24];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    (head[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]).then(|| {
        [
            u32::from_be_bytes([head[16], head[17], head[18], head[19]]),
            u32::from_be_bytes([head[20], head[21], head[22], head[23]]),
        ]
    })
}

/// The Lighting row's value now, as `settings.set` takes it back.
fn lighting_now(game: &mut dyn Link) -> Result<Value, String> {
    let listed = game.call(SETTINGS_LIST, json!({"prefix": LIGHTING_KEY}))?;
    listed["settings"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["key"] == LIGHTING_KEY)
        .map(|s| s["value"].clone())
        .filter(|v| !v.is_null())
        .ok_or_else(|| "settings.list: the game has no Lighting setting".to_owned())
}

/// `stage.shoot`'s game half: let the game run to [`SHOT_TICK`], then in
/// each of [`LIGHTINGS`] put the light on the game, and for each camera
/// place the view and capture the next frame, copying the PNG to
/// `<out>/<bay>-<shot>-<lighting>.png`; with [`Plan::first`], release the
/// view and capture the player's own as [`FIRST_SHOT`]. The game is never
/// paused: a held game draws no frame to capture. The view is released and
/// the player's own Lighting put back whatever happens.
pub fn shoot(game: &mut dyn Link, plan: &Plan) -> Result<Value, String> {
    std::fs::create_dir_all(&plan.out).map_err(|e| format!("{}: {e}", plan.out.display()))?;
    // Read first: a light that cannot be put back is not changed.
    let own = lighting_now(game)?;
    let shot = shoot_each(game, plan);
    let _ = game.call(agent_proto_render::method::RENDER_VIEW, json!({"reset": true}));
    let restored = game.call(SETTINGS_SET, json!({"key": LIGHTING_KEY, "value": own}));
    match (shot, restored) {
        (shot, Ok(_)) => shot,
        (Ok(_), Err(e)) => Err(format!("the shots are taken, but the game's Lighting was not put back: {e}")),
        (Err(why), Err(e)) => Err(format!("{why} (and the game's Lighting was not put back: {e})")),
    }
}

fn shoot_each(game: &mut dyn Link, plan: &Plan) -> Result<Value, String> {
    game.call(
        method::WAIT,
        json!({"until": {"map_ticks": SHOT_TICK}, "timeout_ms": 60_000}),
    )?;
    let mut taken = Vec::new();
    for lighting in LIGHTINGS {
        game.call(SETTINGS_SET, lighting_params(lighting))?;
        game.call(
            method::WAIT,
            json!({"until": {"ticks": LIGHT_TICKS}, "timeout_ms": 60_000}),
        )?;
        taken.push(shoot_in(game, plan, lighting)?);
    }
    // One light at a time is one change of light; the answer keeps the two
    // pictures of a shot together.
    let count = taken.first().map_or(0, Vec::len);
    let shots: Vec<Value> = (0..count).flat_map(|i| taken.iter().map(move |t| t[i].clone())).collect();
    let tick = shots.first().map_or(Value::Null, |s| s["tick"].clone());
    Ok(json!({ "bay": plan.bay, "tick": tick, "dir": plan.out, "shots": shots }))
}

/// Every shot of `plan` in the light the game is under, `lighting`.
fn shoot_in(game: &mut dyn Link, plan: &Plan, lighting: Lighting) -> Result<Vec<Value>, String> {
    let mut shots = Vec::new();
    for camera in &plan.cameras {
        let pose = ViewParams {
            eye: Some(camera.eye),
            yaw: Some(camera.yaw),
            pitch: Some(camera.pitch),
            fov: Some(camera.fov),
            reset: false,
        };
        game.call(
            agent_proto_render::method::RENDER_VIEW,
            serde_json::to_value(&pose).map_err(|e| e.to_string())?,
        )?;
        let at = json!({
            "eye": camera.eye, "yaw": camera.yaw, "pitch": camera.pitch, "fov": camera.fov,
        });
        shots.push(capture(game, plan, lighting, &camera.name, &at)?);
    }
    if plan.first {
        game.call(agent_proto_render::method::RENDER_VIEW, json!({"reset": true}))?;
        shots.push(capture(game, plan, lighting, FIRST_SHOT, &Value::Null)?);
    }
    Ok(shots)
}

/// The next frame the game shows, kept as the shot `shot` in `lighting`.
fn capture(game: &mut dyn Link, plan: &Plan, lighting: Lighting, shot: &str, camera: &Value) -> Result<Value, String> {
    let taken = game.call(agent_proto_render::method::RENDER_CAPTURE, json!({}))?;
    let from = taken["path"].as_str().ok_or("render.capture answered no path")?;
    let name = lighting.name();
    let to = plan.out.join(format!("{}-{shot}-{name}.png", plan.bay));
    std::fs::copy(from, &to).map_err(|e| format!("{from} to {}: {e}", to.display()))?;
    Ok(json!({
        "name": shot,
        "lighting": name,
        "path": to,
        "size": png_size(&to),
        "tick": taken["tick"],
        "camera": camera,
    }))
}

/// `stage.listen`'s game half: start the host cue `cue` and meter it
/// through the mixer's output bus (`audio.meter {play}`).
pub fn listen(game: &mut dyn Link, cue: &str) -> Result<Value, String> {
    game.call(method::AUDIO_METER, json!({ "play": cue }))
}

impl Play {
    /// `stage.open` with no game of its own: start `h2 play --editor` on
    /// the stage's package, paired and shown in the Game panel. It needs
    /// no open map: the level is the package, served from the data root
    /// like any other, so there is no override directory.
    pub(super) fn start_stage(&mut self, app: &mut App) -> Result<(), String> {
        let launch = self.stage_launch(app)?;
        self.run_launch(app, launch)?;
        Ok(())
    }

    pub(super) fn stage_launch(&mut self, app: &App) -> Result<launch::Launch, String> {
        let before = Preflight::here(app, &self.h2_path);
        before.check().map_err(|r| r.why())?;
        self.unbound_launch(before, STAGE_MAP.into())
    }

    /// An editor game with no edits taken from the open document.
    pub(super) fn unbound_launch(&mut self, before: Preflight, level: String) -> Result<launch::Launch, String> {
        let h2 = before.image.ok_or_else(|| Refusal::NoImage.why())?;
        let disc = before.disc.ok_or_else(|| Refusal::NoDisc.why())?;
        self.launches += 1;
        let socket = launch::socket_for_launch(self.launches);
        if let Some(d) = socket.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::remove_file(&socket);
        Ok(launch::Launch {
            h2,
            disc,
            data: before.data,
            disc_level: false,
            level,
            socket,
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: None,
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        })
    }
}

/// The bay a call names, or the flat one.
pub fn bay_or_default(bay: Option<&str>) -> &str {
    bay.unwrap_or(STAGE_BAY)
}

#[cfg(test)]
mod tests;
