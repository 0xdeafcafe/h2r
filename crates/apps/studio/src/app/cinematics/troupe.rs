//! The people of a cinematic as Studio's own picture has them
//! (docs/apps/studio/cinematics.md, "People in the picture"): each at its
//! place at a tick, in the pose its Body track has there, with its mouth as
//! the build moves it. All of it comes from the document each time it is
//! asked for, so a key that is dragged shows at once. The viewport draws
//! them over the level (`viewport::ghost`).
//!
//! Their models ([`App::piece_model`]) and their animations
//! ([`App::chain_read`]) are read in the background, and somebody whose next
//! animation is read stands as he was drawn last. Their mouth shapes and the
//! mouths of their lines are read once and kept.

use std::collections::HashMap;
use std::sync::Arc;

use ::workspace::cinematic::{Key, Player};
use ::workspace::cinematic::key_curves::mouth::{Amounts, Shape};
use ::workspace::cinematic::play::Acting;
use ::workspace::cinematic::timeline::{Actor, Body, Kind};
use ::workspace::cinematic::walk::Mouth;
use anim_edit::mouth::Face;
use assets::ResourceFiles;
use map::TagId;
use scenario_edit::geometry;
use scenario_edit::native_view::posed_nodes;
use scenario_edit::native_view::preview::{Matrix, Piece};
use tags::anim_sample::{NodeDefault, Pose};
use tags::sound::MOUTH_HZ;

use super::disc::Sampled;
use super::line::camera_of;
use super::set_piece::SetPiece;
use super::told::Light;
use crate::app::App;
use crate::app::anim::{AnimError, ShapeFrom};
use crate::app::anim::player::{Chain, remap, rest};
use crate::app::art_reads::is_reading;
use crate::app::audition::sound_named;
use crate::app::piece_models::Model;
use crate::app::tag_api::find_tag;

/// One of the cast as the picture has him.
#[derive(Clone, Default)]
pub struct Acted {
    pub actor: String,
    /// The object he is, as `bipd:path`.
    pub object: Option<String>,
    /// Where he stands.
    pub position: [f64; 3],
    /// None while his model or his clip is read, or when it can't be.
    pub piece: Option<Arc<Piece>>,
    /// Each of his bones, in the level.
    pub nodes: Vec<Matrix>,
    /// What holds all of him: where, and how far round.
    pub sphere: ([f32; 3], f32),
    pub mouth: Mouth,
    /// How much of each shape his mouth makes. What the sound of a line
    /// moves is `open`.
    pub amounts: Amounts,
    /// What the picture has not got of him, and why.
    pub notes: Vec<String>,
}

#[derive(Default)]
pub struct People {
    /// In the cast's order.
    pub cast: Vec<Acted>,
    /// A model, a clip or a line is still read.
    pub reading: bool,
    /// The light a level's own cutscene puts on them.
    pub light: Option<Light>,
    /// What the picture has not got of a level's own, and why.
    pub notes: Vec<String>,
}

/// The place in the scene and the turn of a camera clip's bone at a frame.
fn seen(pose: &Pose, bone: usize) -> Option<Key> {
    let n = pose.nodes.get(bone)?;
    (n.has_rotation && n.has_translation)
        .then(|| Key { position: n.translation, orientation: jma::camera_track::yaw_pitch_roll(n.rotation) })
}

/// The mouth of a model, on its own bones.
struct Rig {
    face: Face,
    /// The game's own overlay for speech.
    talk: Option<Pose>,
    /// Which drafts of shapes it was read with.
    drafts: Vec<(u64, Option<u64>)>,
}

type Curve = Result<Option<Arc<[u8]>>, String>;

/// How somebody was drawn last.
struct Drawn {
    object: Option<String>,
    piece: Arc<Piece>,
    nodes: Vec<Matrix>,
    sphere: ([f32; 3], f32),
}

/// What was read of the level for the picture.
#[derive(Default)]
pub(crate) struct Troupe {
    /// The map it is of.
    of: Option<(String, u64)>,
    /// What each actor is, by its tag and its object.
    objects: HashMap<(Option<String>, String), String>,
    /// Tags by `group:path`.
    tags: HashMap<String, TagId>,
    /// The script of the cinematic `drawn` is of.
    shown: String,
    /// Each of the cast as he was drawn last, by his name.
    drawn: HashMap<String, Drawn>,
    /// Graphs with those they inherit from, and how many drafts they had.
    chains: HashMap<TagId, (usize, Result<Chain, String>)>,
    /// By `group:path`.
    rigs: HashMap<String, Result<Rig, String>>,
    /// The mouth each sound has, by its path, as the packages had it.
    curves: HashMap<String, ((u64, String), Curve)>,
    /// What the picture last had not of each of the cast.
    notes: HashMap<String, Vec<String>>,
}

/// The rest of the model's bones.
fn defaults(piece: &Piece) -> Vec<NodeDefault> {
    let of = |n: &scenario_edit::native_view::SkeletonNode| NodeDefault {
        parent: n.parent,
        rotation: n.rotation,
        translation: n.translation,
        scale: n.scale,
    };
    piece.skeleton.iter().map(of).collect()
}

/// What holds `nodes`, and as much round them as the model is large.
fn sphere(piece: &Piece, nodes: &[Matrix]) -> ([f32; 3], f32) {
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    let ends = nodes.iter().fold([[f32::MAX; 3], [f32::MIN; 3]], |[lo, hi], n| {
        [std::array::from_fn(|k| lo[k].min(n.position[k])), std::array::from_fn(|k| hi[k].max(n.position[k]))]
    });
    let middle = std::array::from_fn(|k| (ends[0][k] + ends[1][k]) * 0.5);
    let round = piece.bounds().map_or(0.0, |(lo, hi)| far(lo, hi) * 0.5);
    (middle, far(ends[0], middle) + round)
}

impl Troupe {
    /// Forgets another map.
    fn follow(&mut self, app: &App) {
        let now = (app.sound_key(TagId::NULL).0, app.session.world_rev());
        if self.of.as_ref() != Some(&now) {
            *self = Troupe { of: Some(now), ..Troupe::default() };
        }
    }

    /// Forgets what other pages change: the mouth shapes and the mouths of
    /// sounds. How they were drawn is of the picture that was left.
    pub(crate) fn rest(&mut self) {
        self.drawn.clear();
        self.rigs.clear();
        self.curves.clear();
    }

    /// Has every animation read again.
    #[cfg(all(test, feature = "native"))]
    pub(crate) fn forget_animations(&mut self) {
        self.chains.clear();
    }

    /// Has `him` as he was drawn last while what he does now is `reading`,
    /// and keeps how he is drawn for the next time.
    fn stand(&mut self, him: &mut Acted, reading: bool) {
        if let Some(piece) = &him.piece {
            let drawn = Drawn { object: him.object.clone(), piece: Arc::clone(piece), nodes: him.nodes.clone(), sphere: him.sphere };
            self.drawn.insert(him.actor.clone(), drawn);
            return;
        }
        if !reading {
            self.drawn.remove(&him.actor);
            return;
        }
        let Some(last) = self.drawn.get(&him.actor).filter(|last| last.object == him.object) else { return };
        him.piece = Some(Arc::clone(&last.piece));
        him.nodes.clone_from(&last.nodes);
        him.sphere = last.sphere;
    }

    /// What the picture last had not got of `actor`, and why.
    pub(crate) fn notes(&self, actor: &str) -> &[String] {
        self.notes.get(actor).map_or(&[], Vec::as_slice)
    }

    fn tag(&mut self, app: &App, name: &str) -> Result<TagId, String> {
        if let Some(id) = self.tags.get(name) {
            return Ok(*id);
        }
        let id = find_tag(app.shown_tags(), name).ok_or_else(|| format!("the level has no {name}"))?;
        self.tags.insert(name.to_owned(), id);
        Ok(id)
    }

    /// Graph `graph` with those it inherits from, or that they are on their
    /// way.
    fn chain(&mut self, app: &mut App, graph: TagId) -> Result<&mut Chain, String> {
        let drafts = app.anim_docs(graph).len();
        let stale = |(had, chain): &(usize, Result<Chain, String>)| *had != drafts || chain.as_ref().is_ok_and(|c| c.stale(app));
        if self.chains.get(&graph).is_none_or(stale) {
            let read = app.chain_read(graph);
            if let Err(why) = &read
                && is_reading(why)
            {
                return Err(why.clone());
            }
            self.chains.insert(graph, (drafts, read));
        }
        match &mut self.chains.get_mut(&graph).expect("just read").1 {
            Ok(chain) => Ok(chain),
            Err(why) => Err(why.clone()),
        }
    }

    /// The camera animation `animation` of `graph` has at each frame, in
    /// the frame of what it is played from.
    fn camera(&mut self, app: &mut App, files: &mut ResourceFiles, graph: &str, animation: &str) -> Result<Vec<Key>, String> {
        let id = self.tag(app, &format!("jmad:{graph}"))?;
        let chain = self.chain(app, id)?;
        let bones = chain.bones().to_vec();
        let named = |n: &Option<String>| n.as_ref().is_some_and(|n| n.to_ascii_lowercase().contains("camera"));
        let bone = bones.iter().position(named).unwrap_or(0);
        let entry = chain.animations.iter().find(|a| a.name.eq_ignore_ascii_case(animation));
        let (clip, frames) = entry.map(|a| (a.clip, a.frames)).ok_or_else(|| format!("{graph} has no animation {animation:?}"))?;
        (0..frames.min(::workspace::cinematic::KEYS_MAX))
            .map(|frame| {
                let pose = chain.sample_round(app, files, clip, frame as f64, false, &bones).map_err(|e| e.to_string())?;
                seen(&pose, bone).ok_or_else(|| format!("{animation:?} of {graph} does not move a camera"))
            })
            .collect()
    }

    /// The mouth of `object`, whose model has the bones `names`.
    fn rig(&mut self, app: &mut App, files: &mut ResourceFiles, object: &str, names: &[Option<String>]) -> Result<&Rig, String> {
        let id = self.tag(app, object)?;
        let graph = app.face_graph_read(id).map_err(|e| e.to_string())?;
        let steps = |doc: u64| app.anim_doc(doc).ok().and_then(|d| d.step_serial());
        let drafts: Vec<_> = app.anim_docs(graph).into_iter().map(|doc| (doc, steps(doc))).collect();
        let fresh = |rig: &Result<Rig, String>| rig.as_ref().map_or(true, |r| r.drafts == drafts);
        if !self.rigs.get(object).is_some_and(fresh) {
            let rig = self.read_rig(app, files, graph, names, drafts);
            if let Err(why) = &rig
                && is_reading(why)
            {
                return Err(why.clone());
            }
            self.rigs.insert(object.to_owned(), rig);
        }
        self.rigs[object].as_ref().map_err(String::clone)
    }

    fn read_rig(
        &mut self,
        app: &mut App,
        files: &mut ResourceFiles,
        graph: TagId,
        names: &[Option<String>],
        drafts: Vec<(u64, Option<u64>)>,
    ) -> Result<Rig, String> {
        let chain = self.chain(app, graph)?;
        let shapes = chain.mouth_shapes(app, files).map_err(|e| e.to_string())?;
        let from: Vec<Option<String>> = shapes.nodes.iter().map(|n| n.name.clone()).collect();
        let mut face = Face::default();
        // A jaw that is turned is a guess: the game has nothing that does it.
        for row in shapes.rows.iter().filter(|r| r.from != ShapeFrom::Jaw) {
            if let Some(change) = shapes.face.get(row.shape) {
                face.set(row.shape, remap(change.clone(), &from, names));
            }
        }
        let talk = match chain.talk() {
            Some(clip) => Some(chain.sample_round(app, files, clip, 0.0, false, names).map_err(|e| e.to_string())?),
            None => None,
        };
        // One of a graph it inherits from.
        if let Some(talk) = talk.as_ref().filter(|_| face.get(Shape::Open).is_none()) {
            face.set(Shape::Open, talk.clone());
        }
        Ok(Rig { face, talk, drafts })
    }

    /// How far the mouth the sound `path` has is open, `time` ticks in.
    fn open_at(&mut self, app: &mut App, path: &str, time: f64) -> Result<f64, String> {
        let id = match self.tag(app, &format!("snd!:{path}")) {
            Ok(id) => id,
            // By another case.
            Err(why) => sound_named(app.shown_tags(), path).ok_or(why)?,
        };
        let curve = match app.mouth_edited(id, 0, 0) {
            Some(drawn) => Some(drawn),
            None => {
                let now = (app.package_sets.rev(), app.write_target_name());
                if self.curves.get(path).is_none_or(|(was, _)| *was != now) {
                    let read = app.sound_mouth(id, 0, 0).map_err(|e| e.to_string());
                    if let Err(why) = &read
                        && is_reading(why)
                    {
                        return Err(why.clone());
                    }
                    self.curves.insert(path.to_owned(), (now, read));
                }
                self.curves[path].1.clone()?
            }
        };
        let tick = (time / f64::from(::workspace::cinematic::timeline::RATE) * f64::from(MOUTH_HZ)).max(0.0) as usize;
        Ok(curve.and_then(|c| c.get(tick).copied()).map_or(0.0, |open| f64::from(open) / 255.0))
    }

    /// The pose the Body track has him in, on the model's bones. Where it
    /// plays nothing, or only comes in, he stands as his animations have him
    /// idle.
    fn body(&mut self, app: &mut App, files: &mut ResourceFiles, acting: &Acting, tick: u32, names: &[Option<String>], him: &mut Acted) -> Pose {
        let mut pose = rest(names.len());
        let covers = acting.body.first().is_some_and(|b| b.weight >= 1.0 && matches!(b.body, Body::Animation { .. }));
        if !covers {
            match self.idle(app, files, tick, names, him) {
                Ok(Some(idle)) => pose = idle,
                Ok(None) => {}
                Err(why) => him.notes.push(why),
            }
        }
        for posed in &acting.body {
            let Body::Animation { graph, animation, looped, .. } = &posed.body else {
                him.notes.push("A recording is only played by the game".into());
                continue;
            };
            let sampled = (|| {
                let id = self.tag(app, &format!("jmad:{graph}"))?;
                let chain = self.chain(app, id)?;
                let entry = chain.find(animation).ok_or_else(|| format!("{graph} has no animation {animation:?}"))?;
                let entry = &chain.animations[entry];
                if entry.kind == "overlay" {
                    return Err(format!("{animation:?} only goes over another animation"));
                }
                let clip = entry.clip;
                chain.sample_round(app, files, clip, posed.time, *looped, names).map_err(|e| e.to_string())
            })();
            match sampled {
                Ok(sampled) => pose.mix(&sampled, posed.weight as f32),
                Err(why) => him.notes.push(why),
            }
        }
        pose
    }

    fn idle(&mut self, app: &mut App, files: &mut ResourceFiles, tick: u32, names: &[Option<String>], him: &Acted) -> Result<Option<Pose>, String> {
        let Some(object) = &him.object else { return Ok(None) };
        let id = self.tag(app, object)?;
        // Scenery and the like have no animations: they are as they rest.
        let graph = match app.face_graph_read(id) {
            Ok(graph) => graph,
            Err(AnimError::Failed(why)) if is_reading(&why) => return Err(why),
            Err(_) => return Ok(None),
        };
        let chain = self.chain(app, graph)?;
        let Some(clip) = chain.idle() else { return Ok(None) };
        chain.sample_round(app, files, clip, f64::from(tick), true, names).map(Some).map_err(|e| e.to_string())
    }

    /// Lays his mouth over `pose`, which has every bone's place.
    fn mouth(&mut self, app: &mut App, files: &mut ResourceFiles, pose: &mut Pose, names: &[Option<String>], him: &mut Acted) -> Result<(), String> {
        let object = him.object.clone().unwrap_or_default();
        match &him.mouth {
            Mouth::Shut => return Ok(()),
            Mouth::Shapes(had) => him.amounts = *had,
            Mouth::Sound { sound, time, .. } => {
                let open = self.open_at(app, sound, *time)?;
                him.amounts.set(Shape::Open, open);
            }
        }
        let rig = self.rig(app, files, &object, names)?;
        let change = if matches!(him.mouth, Mouth::Sound { .. }) {
            // The game has the one overlay for what a sound says.
            let talk = rig.talk.as_ref().ok_or("its animations have no \"talk\", which is what the sound of a line moves")?;
            return pose.add_overlay(talk, him.amounts.get(Shape::Open) as f32).map_err(|e| e.to_string());
        } else if rig.face.get(Shape::Open).is_none() {
            return Err("its animations have no \"talk\" and no \"mouth_open\" to open it with".into());
        } else {
            rig.face.with(&him.amounts, names.len())?
        };
        pose.add_overlay(&change, 1.0).map_err(|e| e.to_string())
    }

    /// Puts `him` where he is at `tick`, as he is there. Whether his model
    /// or a clip of his is still read.
    fn act(&mut self, app: &mut App, actor: &Actor, acting: &Acting, tick: u32, him: &mut Acted) -> Result<bool, String> {
        let key = (actor.tag.clone(), actor.object.clone());
        let object = match self.objects.get(&key) {
            Some(object) => object.clone(),
            None => {
                let object = app.cinematic_object_of(actor).ok_or("The level has nobody by that name")?;
                self.objects.insert(key, object.clone());
                object
            }
        };
        him.object = Some(object.clone());
        let piece = match app.piece_model(&format!("tag:{object}")) {
            Model::Reading => return Ok(true),
            Model::Ready(piece) => piece,
            Model::None(why) => return Err(format!("There is no picture of {object}: {why}")),
        };
        let mut files = app.shown_raw_files()?;
        let names = &piece.node_names;
        let pose = self.body(app, &mut files, acting, tick, names, him);
        if him.notes.iter().any(|why| is_reading(why)) {
            return Ok(true);
        }
        let mut pose = pose.merged(&defaults(&piece)).map_err(|e| e.to_string())?;
        if let Err(why) = self.mouth(app, &mut files, &mut pose, names, him) {
            him.notes.push(format!("The mouth doesn't move: {why}"));
        }
        let [forward, left, up] = geometry::rotation([acting.yaw as f32, 0.0, 0.0]);
        let place = Matrix { scale: 1.0, forward, left, up, position: acting.position.map(|v| v as f32) };
        him.nodes = posed_nodes(&piece.skeleton, &pose, &place)?;
        him.sphere = sphere(&piece, &him.nodes);
        him.piece = Some(piece);
        Ok(false)
    }
}

impl App {
    /// The cameras of the shots of `piece` that play an animation.
    pub(super) fn cinematic_cameras(&mut self, piece: &SetPiece) -> Sampled {
        let mut sampled = Sampled::default();
        let wanted: std::collections::BTreeSet<_> = piece.calls.iter().filter_map(camera_of).collect();
        if wanted.is_empty() {
            return sampled;
        }
        self.sync_tags();
        let mut files = match self.shown_raw_files() {
            Ok(files) => files,
            Err(why) => {
                sampled.reading = is_reading(&why);
                sampled.notes.push(why);
                return sampled;
            }
        };
        let mut troupe = std::mem::take(&mut self.cinematics.troupe);
        troupe.follow(self);
        // Nothing is sampled before every graph is in: this is asked again
        // in each frame until then.
        let graphs: std::collections::BTreeSet<_> = wanted.iter().map(|(graph, _)| graph).collect();
        for graph in graphs {
            let read = troupe.tag(self, &format!("jmad:{graph}")).and_then(|id| troupe.chain(self, id).map(drop));
            sampled.reading |= read.is_err_and(|why| is_reading(&why));
        }
        if sampled.reading {
            self.cinematics.troupe = troupe;
            return sampled;
        }
        for (graph, animation) in wanted {
            match troupe.camera(self, &mut files, &graph, &animation) {
                Ok(keys) => drop(sampled.keys.insert((graph, animation), keys)),
                Err(why) if is_reading(&why) => sampled.reading = true,
                Err(why) => sampled.notes.push(format!("A shot has no camera: {why}")),
            }
        }
        self.cinematics.troupe = troupe;
        sampled
    }

    /// The cast of the shown cinematic at `tick`: in one of the level's own,
    /// and in one that calls scripts, those who are there then.
    pub fn cinematic_people(&mut self, tick: u32) -> People {
        self.cinematic_tell();
        let mut people = People::default();
        let tool = &self.cinematics;
        let disc = tool.disc.disc().or(tool.disc.called());
        let own = tool.shown_authored().and_then(|i| tool.authored.docs.get(i));
        // A package's own is there with what its calls do, once they read.
        let whole = disc.map(|d| &d.doc).or(own).and_then(|doc| Some((Player::new(doc).ok()?, doc.to_timeline(), doc.script.clone())));
        let Some((player, line, script)) = whole else {
            people.notes.extend(tool.disc.why().map(str::to_owned));
            return people;
        };
        let at = f64::from(tick);
        let (mut frame, mouths) = (player.at(at), player.mouths(at));
        if disc.is_none() {
            people.notes.extend(tool.disc.why().map(str::to_owned));
        }
        let there: Vec<bool> = line.cast.iter().map(|a| disc.is_none_or(|d| d.there(&a.object, tick))).collect();
        if let Some(disc) = disc {
            people.light = disc.light(tick);
            people.reading = disc.reading;
            people.notes.clone_from(&disc.notes);
            let flags = tool.level().map_or(&[][..], |l| l.flags.as_slice());
            let walks = |name: &str| line.main.tracks.iter().any(|t| t.kind == Kind::Move && !t.clips.is_empty() && line.main.actor_of(t.id) == Some(name));
            for (actor, acting) in line.cast.iter().zip(&mut frame.actors) {
                let anchored = acting.body.iter().any(|b| matches!(b.body, Body::Animation { anchor: Some(_), .. }));
                let placed = anchored || walks(&actor.name);
                if let Some(put) = disc.teleported(&actor.object, tick, flags).filter(|_| !placed) {
                    (acting.position, acting.yaw) = put;
                }
            }
        }
        // Out of the tool while it reads the level through the app.
        self.sync_tags();
        let mut troupe = std::mem::take(&mut self.cinematics.troupe);
        troupe.follow(self);
        if troupe.shown != script {
            troupe.drawn.clear();
            troupe.shown = script;
        }
        for (((actor, acting), mouth), there) in line.cast.iter().zip(&frame.actors).zip(mouths).zip(there) {
            if !there {
                continue;
            }
            let mut him = Acted { actor: actor.name.clone(), position: acting.position, mouth, ..Acted::default() };
            let mut reading = false;
            match troupe.act(self, actor, acting, tick, &mut him) {
                Ok(still) => reading = still,
                Err(why) => him.notes.push(why),
            }
            let said = him.notes.len();
            him.notes.retain(|why| !is_reading(why));
            reading |= him.notes.len() < said;
            troupe.stand(&mut him, reading);
            people.reading |= reading;
            people.cast.push(him);
        }
        troupe.notes = people.cast.iter().map(|him| (him.actor.clone(), him.notes.clone())).collect();
        self.cinematics.troupe = troupe;
        people
    }
}
