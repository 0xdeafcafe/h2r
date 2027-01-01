//! A Halo 3 film as Halo 2's own films are made (docs/games/h3/missions.md,
//! "Films"): its cameras as the clips of one animation graph, and whoever is
//! in it as scenery that plays clips from the scene's anchor.
//!
//! An actor is scenery whatever it is in Halo 3, a biped, a vehicle or a
//! weapon. A film moves every bone of it, so it needs no mind, no physics
//! and no numbers of its own, and a body that only a film has converts as
//! any other.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1_store::Refs;
use h3_map::TagId as H3Id;
use h3_map::campaign::films::{Camera, Film, Shot};
use h3_map::resource::MapSet;
use map::FourCC;
use tags::repo::TagKey;

use crate::animation::{self, Animation, Clip, Graph, GraphNode, Stream};
use crate::faces::{self, Faces, Said};
use crate::objects::{
    Header, HlmtVariant, ModelRefs, Object, Out, h3_key, hlmt_root_variants, mode_out, object_root, render_model,
};
use crate::structure::key;
use crate::vehicles::{read_variants, variant_regions};
use crate::{Result, invalid, model};

const JMAD: FourCC = FourCC(*b"jmad");
const SCEN: FourCC = FourCC(*b"scen");
const HLMT: FourCC = FourCC(*b"hlmt");
/// Where the tags made for films are, under Halo 3's own prefix.
const FOLDER: &str = r"films\";
/// What the graph that moves the camera of a film's screens ends in.
const SCREENS: &str = "@screens";
/// Halo 3's texture camera, a bone that looks along its x and draws
/// nothing. Only a mission that films a screen has it.
const SCREEN_CAMERA: &str = r"objects\cinematics\texture_camera\texture_camera";
const SCREEN_CAMERA_BONE: &str = "null_up";
/// The flags of a bone that is the root of the model an object is drawn by.
const ROOT_BONE: u8 = 5;
/// The name a model's only look has.
const DEFAULT: &str = "default";
/// How far, in degrees, a lens may be from the straight line it is set to.
const LENS_SLACK: f32 = 2.0;

/// The clip of a shot, in its film's graph of cameras.
pub fn clip_name(scene: usize, shot: usize) -> String {
    format!("scene_{scene}_shot_{shot}")
}

/// What a film's cameras are stored as.
pub fn camera_key(prefix: &str, film: &Film) -> TagKey {
    key(prefix, JMAD, &format!("{FOLDER}{}", film.path))
}

/// What the camera of a film's screens is stored as: its clips have the
/// names of the shots' ([`clip_name`]).
pub fn screens_key(prefix: &str, film: &Film) -> TagKey {
    key(prefix, JMAD, &format!("{FOLDER}{}{SCREENS}", film.path))
}

/// A camera's turn as a rotation `[x, y, z, w]` that takes x to where it
/// looks and z to its up. `None` for one that looks nowhere.
fn turn(camera: &Camera) -> Option<[f32; 4]> {
    let unit = |v: [f32; 3]| {
        let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        (length.is_finite() && length > 1e-4).then(|| v.map(|x| x / length))
    };
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let forward = unit(camera.forward)?;
    let left = unit(cross(unit(camera.up)?, forward))?;
    let up = cross(forward, left);
    // Each axis is a column. The largest of the four is divided by.
    let m = |row: usize, column: usize| [forward, left, up][column][row];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let squares = [
        1.0 + 2.0 * m(0, 0) - trace,
        1.0 + 2.0 * m(1, 1) - trace,
        1.0 + 2.0 * m(2, 2) - trace,
        1.0 + trace,
    ];
    let largest = (1..4).fold(0, |best, i| if squares[i] > squares[best] { i } else { best });
    let [x, y, z] = [m(2, 1) - m(1, 2), m(0, 2) - m(2, 0), m(1, 0) - m(0, 1)];
    let [xy, xz, yz] = [m(0, 1) + m(1, 0), m(0, 2) + m(2, 0), m(1, 2) + m(2, 1)];
    let q = match largest {
        0 => [squares[0], xy, xz, x],
        1 => [xy, squares[1], yz, y],
        2 => [xz, yz, squares[2], z],
        _ => [x, y, z, squares[3]],
    };
    let half = 0.5 / squares[largest].sqrt();
    Some(q.map(|v| v * half))
}

/// A camera, a key a tick, on the graph's one node.
fn clip(cameras: &[Camera]) -> Option<Clip> {
    let mut turns: Vec<[f32; 4]> = cameras.iter().map(turn).collect::<Option<_>>()?;
    let moves: Vec<_> = cameras.iter().map(|c| [c.position[0], c.position[1], c.position[2], 0.0]).collect();
    if moves.is_empty() || moves.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    // Two keys blend the short way round only when they are on one side.
    for i in 1..turns.len() {
        let dot: f32 = (0..4).map(|k| turns[i - 1][k] * turns[i][k]).sum();
        if dot < 0.0 {
            turns[i] = turns[i].map(|v| -v);
        }
    }
    let stream = Stream {
        channels: [vec![0], vec![0], Vec::new()],
        values: [vec![turns], vec![moves], Vec::new()],
        ..Stream::default()
    };
    Some(Clip { frames: cameras.len(), nodes: 1, animated_stream: Some(stream), ..Clip::default() })
}

/// The film's cameras as an animation graph of one node, a clip a shot, and
/// what is not in it.
pub fn cameras(film: &Film, prefix: &str) -> Result<(Out, Vec<String>)> {
    clips(film, camera_key(prefix, film), ("camera", 1), |shot| &shot.cameras)
}

/// The camera of a film's screens, as a graph [`screen_camera`] plays.
/// `None` for a film that has none on.
pub fn screens(film: &Film, prefix: &str) -> Result<Option<Out>> {
    if film.scenes.iter().flat_map(|s| &s.shots).all(|s| s.screen.is_empty()) {
        return Ok(None);
    }
    let (out, _) = clips(film, screens_key(prefix, film), (SCREEN_CAMERA_BONE, ROOT_BONE), |shot| &shot.screen)?;
    Ok(Some(out))
}

/// The object whose place and turn are the camera of a film's screens, as an
/// actor of the film. `None` when the mission has none.
pub fn screen_camera<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str) -> Option<Result<Played>> {
    let find = |group| set.main.find_tag(SCREEN_CAMERA, h3_map::FourCc::new(group)?);
    let (object, graph) = (find("scen")?, find("jmad")?);
    Some(actor(set, object, "", &[graph], &Said::new(), prefix))
}

/// One camera of each shot as a clip on the one bone `bone`, and the shots
/// that have none.
fn clips(film: &Film, key: TagKey, bone: (&str, u8), camera: impl Fn(&Shot) -> &[Camera]) -> Result<(Out, Vec<String>)> {
    let mut graph = Graph { path: film.path.clone(), ..Graph::default() };
    graph.nodes.push(GraphNode {
        name: bone.0.into(),
        next_sibling: -1,
        first_child: -1,
        parent: -1,
        model_flags: bone.1,
        joint_flags: 0,
        base_vector: [1.0, 0.0, 0.0],
        vector_range: 0.0,
    });
    let mut lost = Vec::new();
    for (i, scene) in film.scenes.iter().enumerate() {
        for (j, shot) in scene.shots.iter().enumerate() {
            let Some(clip) = clip(camera(shot)).filter(|c| i16::try_from(c.frames).is_ok()) else {
                lost.push(format!("{}: shot {j} of scene {i} has no camera that can be read", film.path));
                continue;
            };
            graph.animations.push(Animation {
                name: clip_name(i, j),
                weight: 1.0,
                loop_frame: 0,
                playback: 0,
                screen: None,
                kind: 0,
                frame_info: 0,
                node_list_checksum: 0,
                parent: -1,
                next: -1,
                frame_events: Vec::new(),
                sound_events: Vec::new(),
                clip,
            });
        }
    }
    if graph.animations.is_empty() {
        return Err(invalid(format!("{}: no shot has a camera", film.path)));
    }
    let (root, raw) = animation::convert(&graph)?;
    Ok((Out { key, root, raw, refs: Refs::new() }, lost))
}

/// A shot's lens in degrees as it starts and as it ends, and how far from
/// the straight line between the two it goes. Halo 2's lens only goes
/// straight.
pub fn lens(shot: &Shot) -> Option<([f32; 2], f32)> {
    let all: Vec<f32> = shot.cameras.iter().map(Camera::degrees).collect::<Option<_>>()?;
    let (&first, &last) = (all.first()?, all.last()?);
    let steps = (all.len() - 1).max(1) as f32;
    let off = all.iter().enumerate().map(|(i, v)| (first + (last - first) * i as f32 / steps - v).abs());
    let off = off.fold(0.0, f32::max);
    Some(([first, last], if off > LENS_SLACK { off } else { 0.0 }))
}

/// What an actor is stored as: one tag for each object in each of its looks.
pub fn actor_key(prefix: &str, object: &TagKey, variant: &str) -> TagKey {
    let path = object.path.strip_prefix(prefix).unwrap_or(&object.path);
    let look = if variant.is_empty() { String::new() } else { format!("@{variant}") };
    key(prefix, SCEN, &format!("{FOLDER}{path}_{}{look}", object.group))
}

/// `graph` on the bones of `nodes`, where it has them in another order, and
/// how many of its channels those have no bone for. `None` when it is on
/// them already.
fn onto(graph: &Graph, nodes: &[model::Node]) -> Option<(Graph, usize)> {
    let same = graph.nodes.len() == nodes.len()
        && graph.nodes.iter().zip(nodes).all(|(a, b)| a.name == b.name && a.parent == b.parent);
    if same {
        return None;
    }
    let to: Vec<_> = graph.nodes.iter().map(|g| nodes.iter().position(|n| n.name == g.name)).collect();
    let mut out = graph.clone();
    let mut dropped = 0;
    for animation in &mut out.animations {
        let (clip, lost) = animation::remap_clip(&animation.clip, &to, nodes.len());
        animation.clip = clip;
        dropped += lost;
    }
    let placed = nodes.iter().map(|n| {
        let had = graph.nodes.iter().find(|g| g.name == n.name);
        GraphNode {
            name: n.name.clone(),
            next_sibling: n.next_sibling,
            first_child: n.first_child,
            parent: n.parent,
            model_flags: had.map_or(1, |g| g.model_flags),
            joint_flags: had.map_or(0, |g| g.joint_flags),
            base_vector: had.map_or([1.0, 0.0, 0.0], |g| g.base_vector),
            vector_range: had.map_or(0.0, |g| g.vector_range),
        }
    });
    out.nodes = placed.collect();
    out.left_arm = graph.left_arm.iter().filter_map(|&n| to.get(n).copied().flatten()).collect();
    Some((out, dropped))
}

/// An actor of a film, and the graph each of its scenes plays on it, in the
/// order they were asked for.
pub struct Played {
    pub object: Object,
    pub graphs: Vec<Option<TagKey>>,
}

/// Converts the object `id` as scenery in the look `variant`, with every
/// graph of `graphs`, and its face makes the words of `said`. A graph that
/// doesn't convert costs the scenes that play it, and is named.
pub fn actor<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    variant: &str,
    graphs: &[H3Id],
    said: &Said,
    prefix: &str,
) -> Result<Played> {
    let source = h3_key(&set.main, id, prefix)?;
    let header = Header::read(&set.main.read_tag(id)?, &source.to_string())?;
    let hlmt = header.model.ok_or_else(|| invalid(format!("{source}: no model (hlmt)")))?;
    let refs = ModelRefs::read(&set.main.read_tag(hlmt)?, &source.to_string())?;
    let render = refs.render.ok_or_else(|| invalid(format!("{source}: no render model")))?;
    let mut losses = Vec::new();
    let (mode_key, drawn) = render_model(set, render, prefix, &mut losses)?;
    let (h1, extra) = model::to_halo1_skinned(&drawn, false)?;
    let mut tags = vec![mode_out(&drawn, mode_key.clone(), &h1, &extra, false)?];

    let speaks = said.keys().any(|(graph, _)| graphs.contains(graph));
    let face = match refs.animation.filter(|_| speaks).map(|own| faces::read(set, own)) {
        Some(Ok(face)) => face,
        Some(Err(why)) => {
            losses.push((source.clone(), format!("its face can't be read, so only its jaw speaks: {why}")));
            None
        }
        None => None,
    };
    let mut played = Vec::with_capacity(graphs.len());
    for &graph in graphs {
        let made = on_bones(set, graph, &drawn.nodes, face.as_ref(), said, prefix);
        let (out, lost) = match made {
            Ok(made) => made,
            Err(why) => {
                losses.push((h3_key(&set.main, graph, prefix)?, format!("nobody moves in the scenes it is for: {why}")));
                played.push(None);
                continue;
            }
        };
        losses.extend(lost.into_iter().map(|why| (out.key.clone(), why)));
        played.push(Some(out.key.clone()));
        if !tags.iter().any(|t: &Out| t.key == out.key) {
            tags.push(out);
        }
    }

    let object_key = actor_key(prefix, &source, variant);
    let model_key = TagKey::new(HLMT, object_key.path.clone());
    let looks = look(&mut set.main, hlmt, &h1, variant, &mut |why| losses.push((object_key.clone(), why)))?;
    let mut hlmt_refs = Refs::new();
    let mode_id = hlmt_refs.id(&mode_key);
    // The engine makes room for clips only on a model that names a graph.
    let first = played.iter().flatten().next().map(|k| hlmt_refs.id(k));
    let root = hlmt_root_variants(&h1, mode_id, None, None, first, &looks)?;
    let mut object_refs = Refs::new();
    let (model_id, drawn_id) = (object_refs.id(&model_key), object_refs.id(&mode_key));
    let object = object_root(&SCEN.0, &header, model_id, drawn_id)?;
    tags.push(Out { key: model_key, root, raw: Vec::new(), refs: hlmt_refs });
    tags.push(Out { key: object_key.clone(), root: object, raw: Vec::new(), refs: object_refs });
    let materials: BTreeSet<_> = drawn.materials.iter().map(|m| m.key.clone()).collect();
    Ok(Played { object: Object { key: object_key, tags, materials, losses }, graphs: played })
}

/// A scene's graph as the model with the bones `nodes` can play it. What is
/// heard in a film is in the film, so a graph's own sounds are left.
fn on_bones<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    nodes: &[model::Node],
    face: Option<&Faces>,
    said: &Said,
    prefix: &str,
) -> Result<(Out, Vec<String>)> {
    let mut graph = animation::read(set, id)?;
    let mut key = h3_key(&set.main, id, prefix)?;
    key.path.insert_str(prefix.len(), FOLDER);
    let mut losses = graph.losses.clone();
    if let Some((moved, dropped)) = onto(&graph, nodes) {
        // Another model can have the same graph on other bones.
        key.path.push_str(&format!("@{:08x}", bones(nodes)));
        losses.push(format!(
            "its bones are in another order than the model's: {} of them, and {dropped} channels have none",
            graph.nodes.len(),
        ));
        graph = moved;
    }
    for clip in &mut graph.animations {
        let Some(lines) = said.get(&(id, clip.name.clone())) else { continue };
        if let Err(why) = faces::speak(face, &mut clip.clip, nodes, lines) {
            losses.push(format!("nobody's mouth moves in `{}`: {why}", clip.name));
        }
    }
    let (root, raw) = animation::convert(&graph)?;
    Ok((Out { key, root, raw, refs: Refs::new() }, losses))
}

/// A number that says which bones these are, in their order.
fn bones(nodes: &[model::Node]) -> u32 {
    let bytes = nodes.iter().flat_map(|n| n.name.bytes().chain([0]));
    bytes.fold(0x811c_9dc5, |hash, b| (hash ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// The one look the actor has, under the name an object without a look of
/// its own asks for.
fn look<R: Read + Seek>(
    map: &mut h3_map::H3Map<R>,
    hlmt: H3Id,
    drawn: &h1_assets::models::h1::Model,
    variant: &str,
    lose: &mut dyn FnMut(String),
) -> Result<Vec<HlmtVariant>> {
    let all = read_variants(map, hlmt)?;
    let wanted = if variant.is_empty() { DEFAULT } else { variant };
    let Some(found) = all.iter().find(|v| v.name == wanted) else {
        if !variant.is_empty() {
            lose(format!("its model has no look `{variant}`, so it has the first of each part"));
        }
        return Ok(Vec::new());
    };
    let (regions, lost) = variant_regions(drawn, found);
    lost.into_iter().for_each(&mut *lose);
    if !found.objects.is_empty() {
        lose(format!("{} objects its look wears are left off", found.objects.len()));
    }
    Ok(vec![HlmtVariant { name: DEFAULT.into(), regions, objects: Vec::new(), states: Vec::new() }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use h1_assets::models::mode::quat_matrix;
    use h3_map::campaign::films::Scene;
    use tags::anim_keys::Kind;

    fn camera(forward: [f32; 3], up: [f32; 3]) -> Camera {
        Camera { position: [1.0, 2.0, 3.0], forward, up, field_of_view: 60.0 }
    }

    #[test]
    fn a_turn_takes_x_to_where_the_camera_looks_and_z_to_its_up() {
        let all = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.6, 0.0, 0.8], [-0.8, 0.0, 0.6]),
        ];
        for (forward, up) in all {
            let m = quat_matrix(turn(&camera(forward, up)).unwrap());
            for row in 0..3 {
                assert!((m[row][0] - forward[row]).abs() < 1e-5, "{forward:?} {m:?}");
                assert!((m[row][2] - up[row]).abs() < 1e-5, "{up:?} {m:?}");
            }
        }
        assert_eq!(turn(&camera([0.0; 3], [0.0, 0.0, 1.0])), None);
        assert_eq!(turn(&camera([0.0, 0.0, 1.0], [0.0, 0.0, 1.0])), None, "its up is where it looks");
    }

    #[test]
    fn a_film_s_cameras_are_a_clip_a_shot() {
        let ahead = camera([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let shot = Shot { cameras: vec![ahead; 3], ..Shot::default() };
        let scene = Scene { shots: vec![shot.clone(), Shot::default(), shot], ..Scene::default() };
        let film = Film { path: r"invented\film".into(), scenes: vec![scene], ..Film::default() };
        let (out, lost) = cameras(&film, r"halo3\").unwrap();
        assert_eq!(out.key.path, r"halo3\films\invented\film");
        assert_eq!(lost.len(), 1, "the shot with no camera: {lost:?}");
        let clip = clip(&film.scenes[0].shots[0].cameras).unwrap();
        assert_eq!(clip.value(0, Kind::Translation, 2), Some([1.0, 2.0, 3.0, 0.0]));
        assert!(cameras(&Film::default(), r"halo3\").is_err());
    }

    #[test]
    fn the_camera_of_a_film_s_screens_is_a_graph_of_its_own() {
        let ahead = camera([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let film = |screen: Vec<Camera>| {
            let filmed = Shot { cameras: vec![ahead; 2], screen, ..Shot::default() };
            let scene = Scene { shots: vec![Shot::default(), filmed], ..Scene::default() };
            Film { path: r"invented\film".into(), scenes: vec![scene], ..Film::default() }
        };
        assert!(screens(&film(Vec::new()), r"halo3\").unwrap().is_none());
        let out = screens(&film(vec![ahead; 2]), r"halo3\").unwrap().unwrap();
        assert_eq!(out.key.path, r"halo3\films\invented\film@screens");
        assert_eq!(out.key, screens_key(r"halo3\", &film(Vec::new())));
    }

    #[test]
    fn a_lens_that_does_not_go_straight_says_by_how_much() {
        let shot = |lens: &[f32]| Shot {
            cameras: lens.iter().map(|&field_of_view| Camera { field_of_view, ..Camera::default() }).collect(),
            ..Shot::default()
        };
        assert_eq!(lens(&shot(&[60.0, 50.0, 40.0])), Some(([60.0, 40.0], 0.0)));
        assert_eq!(lens(&shot(&[60.0, 60.0, 40.0])), Some(([60.0, 40.0], 10.0)));
        assert_eq!(lens(&shot(&[])), None);
    }

    #[test]
    fn a_graph_is_put_on_the_bones_of_the_model() {
        let bone = |name: &str, parent: i16| model::Node {
            name: name.into(),
            parent,
            first_child: -1,
            next_sibling: -1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            distance_from_parent: 0.0,
        };
        let film = Film {
            path: "f".into(),
            scenes: vec![Scene {
                shots: vec![Shot { cameras: vec![camera([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])], ..Shot::default() }],
                ..Scene::default()
            }],
            ..Film::default()
        };
        let clip = clip(&film.scenes[0].shots[0].cameras).unwrap();
        let node = GraphNode {
            name: "hand".into(),
            next_sibling: -1,
            first_child: -1,
            parent: -1,
            model_flags: 1,
            joint_flags: 0,
            base_vector: [1.0, 0.0, 0.0],
            vector_range: 0.0,
        };
        let wave = Animation {
            name: "wave".into(),
            weight: 1.0,
            loop_frame: 0,
            playback: 0,
            screen: None,
            kind: 0,
            frame_info: 0,
            node_list_checksum: 0,
            parent: -1,
            next: -1,
            frame_events: Vec::new(),
            sound_events: Vec::new(),
            clip,
        };
        let graph = Graph { nodes: vec![node], animations: vec![wave], ..Graph::default() };
        assert!(onto(&graph, &[bone("hand", -1)]).is_none());
        let (moved, dropped) = onto(&graph, &[bone("arm", -1), bone("hand", 0)]).unwrap();
        assert_eq!(dropped, 0);
        assert_eq!(moved.nodes.len(), 2);
        assert_eq!(moved.animations[0].clip.value(1, Kind::Translation, 0), Some([1.0, 2.0, 3.0, 0.0]));
        assert_eq!(moved.animations[0].clip.value(0, Kind::Translation, 0), None);
    }
}
