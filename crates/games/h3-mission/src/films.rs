//! The mission's films (docs/games/h3/missions.md, "Films").
//!
//! Halo 3's editor wrote a film's scripts out of its data, and they name
//! that data by its place: this scene of that film, this shot, this actor.
//! Here each such call is the one Halo 2's own films make, on tags the
//! import made of the same data (`h3_convert::films`): the camera is one
//! animation a shot, and each actor is scenery that plays its clips from an
//! anchor at the scene's flag. The waits, fades and function values between
//! them are the scripts' own, translated as any other.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_store::Refs;
use h3_convert::faces::{Said, Spoken};
use h3_convert::films::{camera_key, clip_name, lens};
use h3_convert::scenario::{Placement, SCENERY_PLACEMENT, object_placement, object_type};
use h3_map::campaign::films::{self, Film};
use h3_map::campaign::scripts::{Expr, Kind, Program};
use h3_map::mouth::{HZ, Mouth};
use h3_map::sound::Gestalt;
use h3_map::{H3Map, TagId};
use hs::casts::types;
use map::build::Block;
use tags::repo::TagKey;

use crate::blocks::{at, half, name_in, name32, put_rows, split};
use crate::halo2::Halo2;
use crate::losses::Losses;
use crate::names::Names;
use crate::script::{Frame, Translator, Value};
use crate::text::Node;

/// An actor by its film, scene and place in the scene.
pub type Role = (usize, usize, usize);

const CAMERA: &str = "camera_set_animation_relative";
const LENS: &str = "camera_set_field_of_view";
/// Gives the exposure back to the level.
const EXPOSURE_BACK: &str = "render_exposure_fade_out";
/// What lights a shot's actors.
const LIGHTS: &str = "film_lights_set";
const KEEP: &str = "film_light_keep";
const LAMP: &str = "film_light_add";
/// The stops in one of [`films::Shot::darker`] (default.xex `0x822b9420`).
const DARKER: f32 = 8.0;
const PLAY: &str = "scenery_animation_start_relative";
const MAKE: &str = "object_create_anew";
/// What a film can't be without, with how many arguments.
const NEEDS: [(&str, usize); 5] = [(CAMERA, 4), (LENS, 2), (PLAY, 4), (MAKE, 1), ("object_destroy", 1)];
/// The lens Halo 2's camera has when no script sets one, in degrees.
const USUAL_LENS: f32 = 70.0;
/// The object Halo 3 places a scene's actors from, a place with no model.
const ANCHOR: &str = r"objects\cinematics\cinematic_anchor\cinematic_anchor";
/// The marker Halo 3's texture camera looks from.
const SCREEN_MARKER: &str = "marker";
/// Where the unique numbers of a film's placements begin.
const FIRST_UNIQUE: usize = 0xe000;
/// Where a scenery placement names the look it has. A film's actors have one.
const LOOK: u32 = 0x34;
/// Halo 3's bit for an object only a script makes.
const NOT_PLACED: u32 = 1;

const SHOT: &str = "camera_set_cinematic_scene";
const ANIMATE: &str = "cinematic_scripting_create_and_animate_cinematic_object";
const STAND: &str = "cinematic_scripting_create_and_animate_object_no_animation";
const DESTROY: &str = "cinematic_scripting_destroy_object";
const FADE: &str = "cinematic_scripting_fade_out";

/// What the import made of an actor.
#[derive(Clone, Debug, PartialEq)]
pub struct Cast {
    pub object: TagKey,
    /// The graph its clips are in, `None` for one that stands still.
    pub graph: Option<TagKey>,
}

/// A sound a film plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// As Halo 3 names it.
    pub path: String,
    pub is_loop: bool,
    pub seconds: f32,
}

/// The mission's films, and how each is played here.
#[derive(Clone, Debug, Default)]
pub struct Films {
    /// In the scenario's order, `None` for one that can't be read.
    pub all: Vec<Option<Film>>,
    pub cast: BTreeMap<Role, Cast>,
    /// The camera whose picture a film's screens show, by film.
    pub screens: BTreeMap<usize, Cast>,
    pub sounds: BTreeMap<u32, Sound>,
    pub effects: BTreeMap<u32, String>,
    pub(crate) stage: Stage,
}

/// What the scenario holds for the films, and when it comes and goes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stage {
    /// Each actor's object name.
    actors: BTreeMap<Role, String>,
    /// The name of the anchor that stands on a flag.
    anchors: BTreeMap<String, String>,
    /// How each of their flags is turned: what is ahead, left and up there.
    turns: BTreeMap<String, [[f32; 3]; 3]>,
    /// The object name of the camera of each film's screens.
    screens: BTreeMap<usize, String>,
    /// The first call of each shot by which its scene's anchor stands, with
    /// the shot.
    anchored: BTreeMap<u32, usize>,
    /// The calls that bring an actor into its scene.
    enters: BTreeSet<u32>,
    /// The calls that are the first of their scene.
    opens: BTreeSet<u32>,
    /// The calls that show an actor an earlier shot hid.
    shown_again: BTreeSet<u32>,
    /// The calls that hide one nobody sees.
    idle: BTreeSet<u32>,
}

impl Films {
    /// The films of a mission and the names of what they play. What was
    /// made of the actors is for the import to add.
    pub fn read<R: Read + Seek>(map: &mut H3Map<R>, scenario: &h3_map::tag::Struct) -> (Self, Vec<String>) {
        let mut out = Self::default();
        let mut lost = Vec::new();
        for (i, film) in films::read(map, scenario).into_iter().enumerate() {
            match film {
                Ok(film) => out.all.push(Some(film)),
                Err(why) => {
                    lost.push(format!("film {i} can't be read and is skipped: {why}"));
                    out.all.push(None);
                }
            }
        }
        let shots = out.all.iter().flatten().flat_map(|f| &f.scenes).flat_map(|s| &s.shots);
        let (mut sounds, mut effects) = (BTreeSet::new(), BTreeSet::new());
        for shot in shots {
            sounds.extend(shot.speech.iter().filter_map(|s| s.sound).chain(shot.music.iter().filter_map(|m| m.sound)));
            effects.extend(shot.effects.iter().filter_map(|e| e.effect));
        }
        for id in sounds {
            let Some(path) = map.tag_name(id).map(str::to_owned) else { continue };
            let is_loop = map.tag_group(id).is_ok_and(|g| g.to_string() == "lsnd");
            let ms = if is_loop { None } else { map.read_typed(id).ok().and_then(|t| t.root.int("maximum_play_time")) };
            out.sounds.insert(id.0, Sound { path, is_loop, seconds: ms.unwrap_or(0).max(0) as f32 / 1000.0 });
        }
        for id in effects {
            if let Some(path) = map.tag_name(id) {
                out.effects.insert(id.0, path.to_owned());
            }
        }
        (out, lost)
    }

    /// Whether a film can be played: it was read, and it has its cameras.
    fn plays(&self, film: usize, names: &Names) -> bool {
        let film = self.all.get(film).and_then(Option::as_ref);
        film.is_some_and(|f| names.written.contains(&camera_key(&names.prefix, f)))
    }

    /// The place in its scene of the actor the scripts call `name`.
    fn role(&self, (film, scene): (usize, usize), name: &str) -> Option<Role> {
        let scene_of = self.all.get(film)?.as_ref()?.scenes.get(scene)?;
        let i = scene_of.actors.iter().position(|a| a.name.eq_ignore_ascii_case(name))?;
        Some((film, scene, i))
    }
}

/// The films the scenario has places for: their anchors and actors go into
/// `root`, and into the names the scripts know.
pub fn stage(root: &mut Block, refs: &mut Refs, program: &Program, names: &mut Names, losses: &mut Losses) {
    let mut films = std::mem::take(&mut names.films);
    let anchor = h3_convert::structure::key(&names.prefix, map::FourCC(*b"scen"), ANCHOR);
    if films.all.iter().flatten().next().is_some() && !names.written.contains(&anchor) {
        losses.add("films: the level has no anchor to place their actors from, so nobody is in them");
        films.cast.clear();
    }
    films.stage = Stage::of(program, &films);
    let mut set = Set::of(root, names);
    for scene in films.all.iter().flatten().flat_map(|f| &f.scenes) {
        let Some(place) = names.flags.iter().position(|f| f.eq_ignore_ascii_case(&scene.anchor)) else {
            losses.add(format!("films: the level has no flag `{}` for scene `{}`", scene.anchor, scene.name));
            continue;
        };
        let flag = scene.anchor.to_ascii_lowercase();
        if films.cast.is_empty() || films.stage.anchors.contains_key(&flag) {
            continue;
        }
        let Some(name) = set.add(&anchor, place, names, refs) else { break };
        if let Some(at) = set.flags.get(place) {
            films.stage.turns.insert(flag.clone(), axes(at.rotation));
        }
        films.stage.anchors.insert(flag, name);
    }
    // One who is in many scenes is one object, made again for each.
    let mut known: BTreeMap<(String, TagKey), String> = BTreeMap::new();
    for (&(film, scene, actor), cast) in &films.cast {
        let Some(of) = films.all.get(film).and_then(Option::as_ref).and_then(|f| f.scenes.get(scene)) else { continue };
        let (Some(who), Some(place)) =
            (of.actors.get(actor), names.flags.iter().position(|f| f.eq_ignore_ascii_case(&of.anchor)))
        else {
            continue;
        };
        let as_ = (who.name.to_ascii_lowercase(), cast.object.clone());
        let name = match known.get(&as_) {
            Some(name) => name.clone(),
            None => {
                let Some(name) = set.add(&cast.object, place, names, refs) else {
                    losses.add("films: the level has no more names for objects, so some actors are left out");
                    break;
                };
                known.insert(as_, name.clone());
                name
            }
        };
        films.stage.actors.insert((film, scene, actor), name);
    }
    for (&film, camera) in &films.screens {
        let scenes = films.all.get(film).and_then(Option::as_ref).map_or(&[][..], |f| f.scenes.as_slice());
        let stands = |s: &films::Scene| names.flags.iter().position(|f| f.eq_ignore_ascii_case(&s.anchor));
        let Some(place) = scenes.iter().find_map(stands) else { continue };
        let Some(name) = set.add(&camera.object, place, names, refs) else {
            losses.add("films: the level has no more names for objects, so some screens stay blank");
            break;
        };
        films.stage.screens.insert(film, name);
    }
    set.write(root);
    names.films = films;
}

/// The scenery of the scenario while a film's is added to it.
struct Set {
    names: Vec<Block>,
    palette: Vec<Block>,
    placed: Vec<Block>,
    /// The palette row of each tag added.
    rows: BTreeMap<TagKey, u16>,
    flags: Vec<Placement>,
    first: usize,
}

impl Set {
    fn of(root: &Block, names: &Names) -> Self {
        let real = |b: &Block, at: usize| f32::from_le_bytes(std::array::from_fn(|i| b.bytes[at + i]));
        let flags = split(root, at::FLAGS).into_iter().map(|f| Placement {
            block: "scenery",
            position: std::array::from_fn(|i| real(&f, 0x24 + 4 * i)),
            rotation: [real(&f, 0x30), real(&f, 0x34), 0.0],
            flags: NOT_PLACED,
            ..Placement::default()
        });
        Self {
            names: split(root, at::OBJECT_NAMES),
            palette: split(root, at::SCENERY_PALETTE),
            placed: split(root, at::SCENERY),
            rows: BTreeMap::new(),
            flags: flags.collect(),
            first: names.objects.len(),
        }
    }

    /// An object only a script makes, at a flag, and its name. `None` when
    /// the level has no more names.
    fn add(&mut self, object: &TagKey, flag: usize, names: &mut Names, refs: &mut Refs) -> Option<String> {
        let place = self.flags.get(flag)?;
        if self.names.len() >= map::limits::Limits::ENGINE.object_names {
            return None;
        }
        let n = self.names.len() - self.first;
        let name = format!("h3_film_{n}");
        let slot = *self.rows.entry(object.clone()).or_insert_with(|| {
            let mut row = Block::zeroed(at::SCENERY_PALETTE.1);
            row.tag_ref(0, refs.id(object));
            self.palette.push(row);
            (self.palette.len() - 1) as u16
        });
        let unique = (FIRST_UNIQUE + n) as u32;
        let mut placed = object_placement(place, slot, unique, object_type::SCENERY, SCENERY_PLACEMENT);
        placed.put_u16(2, self.names.len() as u16);
        placed.string_id(LOOK, "default");
        let mut row = Block::zeroed(at::OBJECT_NAMES.1);
        name32(&mut row, 0, &name);
        row.put_u16(0x20, u16::from(object_type::SCENERY)).put_u16(0x22, self.placed.len() as u16);
        debug_assert!(name_in(&row, 0) == name && half(&row, 0x20) != u16::MAX);
        self.names.push(row);
        self.placed.push(placed);
        names.objects.push((name.clone(), true));
        Some(name)
    }

    fn write(self, root: &mut Block) {
        put_rows(root, at::OBJECT_NAMES, self.names);
        put_rows(root, at::SCENERY_PALETTE, self.palette);
        put_rows(root, at::SCENERY, self.placed);
    }
}

fn number(e: &Expr) -> Option<usize> {
    let word = match e.kind {
        Kind::Literal(word) => word,
        _ => return None,
    };
    let n = if e.ty == "short" { i64::from((word >> 16) as i16) } else { i64::from(word as i32) };
    usize::try_from(n).ok()
}

fn is_call(e: &Expr, name: &str) -> bool {
    e.kind == Kind::Builtin && e.name.as_deref() == Some(name)
}

/// The film and the scene a call names.
fn scene_of(e: &Expr) -> Option<(usize, usize)> {
    let args = e.args.as_slice();
    match (e.name.as_deref()?, args) {
        ("cinematic_tag_reference_get_scene", [film, scene]) => Some((number(film)?, number(scene)?)),
        (name, [film, scene, ..]) if name.starts_with("cinematic_scripting_") && name != FADE => {
            Some((number(film)?, number(scene)?))
        }
        _ => None,
    }
}

/// The film a script belongs to.
fn film_of(root: &Expr) -> Option<usize> {
    root.walk().filter(|e| e.kind == Kind::Builtin).find_map(|e| match (e.name.as_deref()?, e.args.as_slice()) {
        ("cinematic_tag_reference_get_cinematic", [film]) => number(film),
        _ => scene_of(e).map(|(film, _)| film),
    })
}

/// The actor a call asks for by its name.
pub fn asked(e: &Expr) -> Option<&str> {
    let name = e.name.as_deref()?;
    (e.kind == Kind::Builtin && name.starts_with("cinematic_object_get")).then_some(())?;
    e.args.first()?.name.as_deref()
}

impl Stage {
    /// Goes through each scene's shots in their order, and notes what each
    /// call changes.
    fn of(program: &Program, films: &Films) -> Self {
        let mut shots: BTreeMap<(usize, usize), BTreeMap<usize, Vec<&Expr>>> = BTreeMap::new();
        for script in &program.scripts {
            let Some(set) = script.root.walk().find(|e| is_call(e, SHOT)) else { continue };
            let [scene, shot, ..] = set.args.as_slice() else { continue };
            let (Some(scene), Some(shot)) = (scene_of(scene), number(shot)) else { continue };
            shots.entry(scene).or_default().entry(shot).or_default().push(&script.root);
        }
        let mut stage = Self::default();
        for (scene, shots) in shots {
            // Who is in the scene by then, and whether he is hidden.
            let mut there: BTreeMap<usize, bool> = BTreeMap::new();
            for (&shot, scripts) in &shots {
                // Several scripts of one shot each take it from the start.
                let before = there.clone();
                for root in scripts {
                    there.clone_from(&before);
                    stage.shot(root, scene, shot, films, &mut there);
                }
            }
        }
        stage
    }

    fn shot(
        &mut self,
        root: &Expr,
        scene: (usize, usize),
        shot: usize,
        films: &Films,
        there: &mut BTreeMap<usize, bool>,
    ) {
        for e in root.walk() {
            if is_call(e, SHOT) && !there.is_empty() {
                self.anchored.insert(e.id.0, shot);
            }
            if is_call(e, ANIMATE) || is_call(e, STAND) {
                let Some(actor) = e.args.get(2).and_then(number) else { continue };
                if there.is_empty() {
                    self.opens.insert(e.id.0);
                    self.anchored.insert(e.id.0, shot);
                }
                match there.insert(actor, false) {
                    None => self.enters.insert(e.id.0),
                    Some(true) => self.shown_again.insert(e.id.0),
                    Some(false) => false,
                };
            }
            if !is_call(e, "object_hide") {
                continue;
            }
            let Some((_, _, actor)) = e.args.first().and_then(asked).and_then(|name| films.role(scene, name)) else {
                continue;
            };
            let hides = e.args.get(1).is_some_and(|on| matches!(on.kind, Kind::Literal(word) if word >> 24 != 0));
            match there.get_mut(&actor) {
                Some(hidden) if *hidden != hides => *hidden = hides,
                _ => {
                    self.idle.insert(e.id.0);
                }
            }
        }
    }
}

/// What the films' actors say over the clips their scripts play, and what of
/// it can't be read.
pub fn said<R: Read + Seek>(map: &mut H3Map<R>, films: &Films, program: &Program) -> (Said, Vec<String>) {
    let mut shots = films.all.iter().flatten().flat_map(|f| &f.scenes).flat_map(|s| &s.shots);
    if shots.all(|s| s.speech.is_empty()) {
        return (Said::new(), Vec::new());
    }
    let sounds = match Gestalt::read(map) {
        Ok(sounds) => sounds,
        Err(why) => return (Said::new(), vec![format!("nobody's mouth moves in the films: {why}")]),
    };
    let mut lost = Vec::new();
    let mut read: BTreeMap<u32, Option<Mouth>> = BTreeMap::new();
    let said = said_over(films, program, &mut |id| {
        let of = read.entry(id.0).or_insert_with(|| {
            sounds.mouth(map, id).unwrap_or_else(|why| {
                let line = map.tag_name(id).unwrap_or_default();
                lost.push(format!("no mouth moves for the line {line}: {why}"));
                None
            })
        });
        of.clone()
    });
    (said, lost)
}

/// [`said`], with the mouth of each sound from `mouth`. A line goes on
/// through the shots after its own, and each clip has its words by when its
/// shot starts.
pub(crate) fn said_over(films: &Films, program: &Program, mouth: &mut dyn FnMut(TagId) -> Option<Mouth>) -> Said {
    let mut out = Said::new();
    for script in &program.scripts {
        let Some(set) = script.root.walk().find(|e| is_call(e, SHOT)) else { continue };
        let Some(shot) = set.args.get(1).and_then(number) else { continue };
        for e in script.root.walk().filter(|e| is_call(e, ANIMATE)) {
            let [film, scene, actor, _, clip, ..] = e.args.as_slice() else { continue };
            let (Some(film), Some(scene), Some(actor)) = (number(film), number(scene), number(actor)) else { continue };
            let of = films.all.get(film).and_then(Option::as_ref).and_then(|f| f.scenes.get(scene));
            let Some((of, actor)) = of.and_then(|s| Some((s, s.actors.get(actor)?))) else { continue };
            let (Some(graph), Some(clip)) = (actor.graph, clip.name.as_ref()) else { continue };
            let starts = |shot: usize| of.shots.iter().take(shot).map(|s| s.cameras.len()).sum::<usize>() as i32;
            for (i, line) in of.shots.iter().enumerate().flat_map(|(i, s)| s.speech.iter().map(move |line| (i, line))) {
                if !line.speaker.eq_ignore_ascii_case(&actor.name) {
                    continue;
                }
                let Some(mouth) = line.sound.and_then(&mut *mouth) else { continue };
                let tick = starts(i) + line.frame as i32 - starts(shot);
                if tick as f32 + mouth.ends() * HZ <= 0.0 {
                    continue;
                }
                let lines = out.entry((graph, clip.clone())).or_default();
                let line = Spoken { tick, mouth };
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
    }
    out
}

/// Whether Halo 2 has the calls a film is made of.
pub fn can_play(halo2: &Halo2) -> bool {
    NEEDS.iter().all(|&(name, n)| halo2.taking(name, n).is_some())
}

/// Whether the script `root` is a film's, and that film isn't played.
pub fn skipped(t: &Translator<'_>, root: &Expr) -> bool {
    if !crate::calls::is_film(root) {
        return false;
    }
    !t.films || film_of(root).is_none_or(|film| !t.names.films.plays(film, t.names))
}

fn statement(node: Node) -> Value {
    Value::of(node, types::VOID)
}

fn real(n: f32) -> Node {
    Node::atom(format!("{n:?}"))
}

/// The name a script has for a tag the import made.
fn tag_name(prefix: &str, key: &TagKey) -> Node {
    Node::name(key.path.strip_prefix(prefix).unwrap_or(&key.path))
}

/// A film's call in Halo 2's words. `None` leaves it to the other rules.
pub fn rewrite<'a>(t: &mut Translator<'a>, name: &str, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<Value> {
    if t.in_film || !t.films {
        return None;
    }
    let names = t.names;
    let films = &names.films;
    Some(match (name, e.args.as_slice()) {
        (SHOT, [scene, shot, flag]) => {
            let flag = t.token(flag, frame)?;
            let scene = scene_of(scene)?;
            let camera = shot_camera(t, scene, number(shot)?, flag);
            let screens = film_screens(t, scene, e);
            camera.map_or_else(|| t.nowhere(e), |camera| statement(Node::begin([camera, screens])))
        }
        (ANIMATE, [film, scene, actor, _, clip, ..]) => {
            let role = (number(film)?, number(scene)?, number(actor)?);
            let clip = t.token(clip, frame)?;
            let actor = enter(t, role, Some(clip), e);
            with_screens(t, actor, role, e)
        }
        (STAND, [film, scene, actor, ..]) => {
            let role = (number(film)?, number(scene)?, number(actor)?);
            let actor = enter(t, role, None, e);
            with_screens(t, actor, role, e)
        }
        (DESTROY, [film, scene, actor, ..]) => {
            match films.stage.actors.get(&(number(film)?, number(scene)?, number(actor)?)) {
                Some(object) => statement(Node::call("object_destroy", [Node::name(object)])),
                None => t.nowhere(e),
            }
        }
        ("object_hide", [_, _]) if films.stage.idle.contains(&e.id.0) => statement(Node::Nothing),
        (get, [_]) if get.starts_with("cinematic_object_get") => {
            let here = t.scene?;
            let found = films.role(here, asked(e)?).and_then(|role| films.stage.actors.get(&role));
            match found {
                Some(object) => Value::of(Node::name(object), types::SCENERY_NAME),
                None => Value { missing: true, ..t.zero(types::OBJECT) },
            }
        }
        ("cinematic_scripting_start_dialogue", [film, scene, shot, line, who]) => {
            let (i, j) = (number(film)?, number(scene)?);
            let said =
                films.all.get(i)?.as_ref()?.scenes.get(j)?.shots.get(number(shot)?)?.speech.get(number(line)?)?;
            let who = t.value(who, types::OBJECT, frame);
            let who = if who.missing || who.unknown { Node::name("none") } else { who.node };
            let Some(sound) = said.sound.and_then(|id| films.sounds.get(&id.0)) else { return Some(t.nowhere(e)) };
            let words =
                if names.lines.words.contains(&said.subtitle) && t.halo2.taking("cinematic_subtitle", 2).is_some() {
                    Node::call("cinematic_subtitle", [Node::name(&said.subtitle), real(sound.seconds)])
                } else {
                    Node::Nothing
                };
            match heard(t, sound, who, said.scale) {
                Some(heard) => statement(Node::begin([words, heard])),
                None => t.nowhere(e),
            }
        }
        ("cinematic_scripting_start_music", [film, scene, shot, music]) => {
            let (i, j) = (number(film)?, number(scene)?);
            let music =
                films.all.get(i)?.as_ref()?.scenes.get(j)?.shots.get(number(shot)?)?.music.get(number(music)?)?;
            let Some(sound) = music.sound.and_then(|id| films.sounds.get(&id.0)) else { return Some(t.nowhere(e)) };
            let played = if music.is_stop { silent(t, sound) } else { heard(t, sound, Node::name("none"), 1.0) };
            played.map_or_else(|| t.nowhere(e), statement)
        }
        ("cinematic_scripting_start_effect", [film, scene, shot, effect, ..]) => {
            let (i, j) = (number(film)?, number(scene)?);
            let of = films.all.get(i)?.as_ref()?.scenes.get(j)?;
            let effect = of.shots.get(number(shot)?)?.effects.get(number(effect)?)?;
            let on = effect.actor.and_then(|actor| films.stage.actors.get(&(i, j, actor)));
            let path = effect.effect.and_then(|id| films.effects.get(&id.0));
            let path = path.filter(|path| names.value("effect", path).is_some());
            let (Some(on), Some(path)) = (on, path) else { return Some(t.nowhere(e)) };
            t.halo2.taking("effect_new_on_object_marker", 3)?;
            let marker = Node::name(&effect.marker);
            statement(Node::call("effect_new_on_object_marker", [Node::name(path), Node::name(on), marker]))
        }
        ("cinematic_lights_initialize_for_shot", [shot]) => {
            let here = t.scene?;
            let lit = lights(t, here, number(shot)?)?;
            statement(lit)
        }
        ("cinematic_lights_destroy", []) => {
            t.halo2.taking(LIGHTS, 1)?;
            statement(Node::call(LIGHTS, [real(0.0)]))
        }
        (FADE, [r, g, b, ticks]) => {
            let colour = [r, g, b].map(|c| t.value(c, types::REAL, frame).node);
            let ticks = t.value(ticks, types::SHORT, frame).node;
            statement(Node::call("fade_out", colour.into_iter().chain([ticks])))
        }
        // The next camera a script sets has Halo 2's own lens again, and a
        // film that was left in the middle holds the exposure no more.
        ("cinematic_destroy", []) => {
            let off = if films.stage.screens.is_empty() { None } else { t.screens.off(t.halo2) };
            let lens = Node::call(LENS, [real(USUAL_LENS), Node::atom("0")]);
            let lit = t.halo2.taking(EXPOSURE_BACK, 1).map(|_| Node::call(EXPOSURE_BACK, [real(0.0)]));
            let dark = t.halo2.taking(LIGHTS, 1).map(|_| Node::call(LIGHTS, [real(0.0)]));
            let ends = [off, lit, dark].map(|n| n.unwrap_or(Node::Nothing));
            statement(Node::begin([lens].into_iter().chain(ends)))
        }
        _ => return None,
    })
}

/// Ahead, left and up of what is turned by a yaw and a pitch.
fn axes([yaw, pitch, _]: [f32; 3]) -> [[f32; 3]; 3] {
    let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
    [[cy * cp, sy * cp, sp], [-sy, cy, 0.0], [-cy * sp, -sy * sp, cp]]
}

/// The lights of a shot: how much of the level's each of its actors keeps, and
/// the lamps he has of his own, placed from the shot's first camera.
fn lights(t: &mut Translator<'_>, (film, scene): (usize, usize), shot: usize) -> Option<Node> {
    t.halo2.taking(LIGHTS, 1)?;
    let names = t.names;
    let stage = &names.films.stage;
    let of = names.films.all.get(film)?.as_ref()?;
    let scene_of = of.scenes.get(scene)?;
    let taken = scene_of.shots.get(shot)?;
    let camera = taken.cameras.first()?;
    let turn = stage.turns.get(&scene_of.anchor.to_ascii_lowercase())?;
    let mut steps = vec![Node::call(LIGHTS, [real(taken.darker * DARKER)])];
    for light in &taken.lights {
        let Some(object) = light.actor.and_then(|a| stage.actors.get(&(film, scene, a))) else { continue };
        let Some(look) = light.look.and_then(|id| of.looks.get(&id.0)) else { continue };
        if look.carried > 0 {
            t.counts.unplaced("a lamp of a film that hangs in the level");
        }
        // What lights an actor with no lamps is a lamp that hangs near him,
        // and those are left out.
        if look.lamps.is_empty() {
            continue;
        }
        steps.push(Node::call(KEEP, [Node::name(object), real(look.level_light)]));
        for lamp in &look.lamps {
            let (toward, color) = (lamp.toward(camera), lamp.light());
            if color.iter().all(|&c| c < 0.001) {
                continue;
            }
            let toward: [f32; 3] = std::array::from_fn(|i| (0..3).map(|k| toward[k] * turn[k][i]).sum());
            let numbers = toward.into_iter().chain(color).map(|v| real((v * 1e4).round() / 1e4));
            steps.push(Node::call(LAMP, [Node::name(object)].into_iter().chain(numbers)));
        }
    }
    Some(Node::begin(steps))
}

/// The camera of a shot, and its lens.
fn shot_camera(t: &mut Translator<'_>, (film, scene): (usize, usize), shot: usize, flag: &str) -> Option<Node> {
    let names = t.names;
    let of = names.films.all.get(film)?.as_ref()?;
    let taken = of.scenes.get(scene)?.shots.get(shot)?;
    names.value("cutscene_flag", flag)?;
    let graph = camera_key(&names.prefix, of);
    names.written.contains(&graph).then_some(())?;
    let clip = Node::name(&clip_name(scene, shot));
    let camera = Node::call(CAMERA, [tag_name(&names.prefix, &graph), clip, Node::name("none"), Node::name(flag)]);
    let Some(([first, last], off)) = lens(taken) else {
        t.counts.unplaced("a shot whose lens can't be read");
        return Some(camera);
    };
    if off > 0.0 {
        t.counts.unplaced("a shot whose lens does not go straight from its first angle to its last");
    }
    let set = |angle: f32, ticks: usize| Node::call(LENS, [real(angle), Node::atom(ticks.to_string())]);
    let then = if (first - last).abs() > 0.1 { set(last, taken.cameras.len() - 1) } else { Node::Nothing };
    Some(Node::begin([camera, set(first, 0), then]))
}

/// What an actor does, and then the shot's screens when he is its first.
fn with_screens(t: &mut Translator<'_>, actor: Value, (film, scene, _): Role, e: &Expr) -> Value {
    let screens = film_screens(t, (film, scene), e);
    if screens.is_nothing() {
        return actor;
    }
    statement(Node::begin([actor.node, screens]))
}

/// Aims the camera whose picture is on the screens in the shot, by the call
/// from which its anchor stands. It is off in a shot that has none, when
/// another of the scene does.
fn film_screens(t: &mut Translator<'_>, (film, scene): (usize, usize), e: &Expr) -> Node {
    let names = t.names;
    let (films, stage) = (&names.films, &names.films.stage);
    let Some(&shot) = stage.anchored.get(&e.id.0) else { return Node::Nothing };
    let of = films.all.get(film).and_then(Option::as_ref).and_then(|f| f.scenes.get(scene));
    let (Some(of), Some(object), Some(camera)) = (of, stage.screens.get(&film), films.screens.get(&film)) else {
        return Node::Nothing;
    };
    if of.shots.iter().all(|s| s.screen.is_empty()) {
        return Node::Nothing;
    }
    let angle = of.shots.get(shot).and_then(|s| s.screen.first()).and_then(films::Camera::degrees);
    let anchor = stage.anchors.get(&of.anchor.to_ascii_lowercase());
    let graph = camera.graph.as_ref().filter(|graph| names.written.contains(graph));
    let (Some(angle), Some(anchor), Some(graph)) = (angle, anchor, graph) else {
        return t.screens.off(t.halo2).unwrap_or(Node::Nothing);
    };
    let object = Node::name(object);
    let clip = Node::name(&clip_name(scene, shot));
    let moves = Node::call(PLAY, [object.clone(), tag_name(&names.prefix, graph), clip, Node::name(anchor)]);
    let made = Node::call(MAKE, [object.clone()]);
    match t.screens.show(t.halo2, object, Node::name(SCREEN_MARKER), real(angle)) {
        Some(aim) => Node::begin([made, moves, aim]),
        None => Node::Nothing,
    }
}

/// An actor comes into a shot, and plays its clip from the anchor.
fn enter<'a>(t: &mut Translator<'a>, role: Role, clip: Option<&str>, e: &'a Expr) -> Value {
    let names = t.names;
    let (films, stage) = (&names.films, &names.films.stage);
    let scene = films.all.get(role.0).and_then(Option::as_ref).and_then(|f| f.scenes.get(role.1));
    let anchor = scene.and_then(|s| stage.anchors.get(&s.anchor.to_ascii_lowercase()));
    let (Some(object), Some(anchor)) = (stage.actors.get(&role), anchor) else { return t.nowhere(e) };
    let (object, anchor) = (Node::name(object), Node::name(anchor));
    let id = e.id.0;
    let mut steps = Vec::new();
    if stage.opens.contains(&id) {
        steps.push(Node::call(MAKE, [anchor.clone()]));
    }
    if stage.enters.contains(&id) {
        steps.push(Node::call(MAKE, [object.clone()]));
    }
    if stage.shown_again.contains(&id) {
        steps.push(Node::call("object_hide", [object.clone(), Node::atom("false")]));
    }
    let graph = films.cast.get(&role).and_then(|c| c.graph.as_ref());
    match (clip, graph) {
        (Some(clip), Some(graph)) => {
            steps.push(Node::call(PLAY, [object, tag_name(&names.prefix, graph), Node::name(clip), anchor]));
        }
        (Some(_), None) => t.counts.unplaced("an actor of a film whose clips did not convert: it stands still"),
        (None, _) => {}
    }
    statement(Node::begin(steps))
}

/// A sound of a film from `from`, or from everywhere. `None` when the level
/// doesn't have it.
fn heard(t: &Translator<'_>, sound: &Sound, from: Node, scale: f32) -> Option<Node> {
    let (group, call) =
        if sound.is_loop { ("looping_sound", "sound_looping_start") } else { ("sound", "sound_impulse_start") };
    t.names.value(group, &sound.path)?;
    t.halo2.taking(call, 3)?;
    Some(Node::call(call, [Node::name(&sound.path), from, real(scale)]))
}

fn silent(t: &Translator<'_>, sound: &Sound) -> Option<Node> {
    let (group, call) =
        if sound.is_loop { ("looping_sound", "sound_looping_stop") } else { ("sound", "sound_impulse_stop") };
    t.names.value(group, &sound.path)?;
    t.halo2.taking(call, 1)?;
    Some(Node::call(call, [Node::name(&sound.path)]))
}

/// The scene a script is of, for the calls that only name an actor.
pub fn scene(root: &Expr) -> Option<(usize, usize)> {
    root.walk().filter(|e| e.kind == Kind::Builtin).find_map(scene_of)
}

/// The tags of actors, and of graphs, that the films ask for: each object in
/// each of its looks, with the roles that play it and the graph of each.
pub fn wanted(films: &[Option<Film>]) -> BTreeMap<(TagId, String), Vec<(Role, Option<TagId>)>> {
    let mut out: BTreeMap<(TagId, String), Vec<_>> = BTreeMap::new();
    for (i, film) in films.iter().enumerate() {
        for (j, scene) in film.iter().flat_map(|f| f.scenes.iter().enumerate()) {
            for (k, actor) in scene.actors.iter().enumerate() {
                let Some(object) = actor.object else { continue };
                out.entry((object, actor.variant.clone())).or_default().push(((i, j, k), actor.graph));
            }
        }
    }
    out
}
