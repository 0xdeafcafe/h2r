//! A Halo 3 animation graph (`jmad`) as a Halo 2 `jmad`
//! (docs/games/h3/animation.md).
//!
//! Halo 3 keeps every animation in a resource group member: a static
//! stream, an animated stream, two flag sets and the root movement, in
//! Halo 2's codecs but big-endian ([`decode_member`]). Each stream is
//! decoded to per-frame values and written again in Halo 2's layout: the
//! static stream as codec 1, the animated stream as codec 3 (codec 8 when
//! the animation names a blend screen), with the same channels. Keyframe
//! codecs (4 to 7) are expanded to every frame. The graph's nodes, blend
//! screens, records, frame events, mode tree (actions, overlays, damage,
//! transitions, IK), weapon list and arm masks carry over field by field;
//! what Halo 2 has no place for is named in [`Graph::losses`].

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use h1_assets::models::SELF_ID;
use h3_map::resource::{MapSet, ResourceData, Target};
use h3_map::tag::Struct;
use h3_map::{H3Map, TagId as H3Id};
use map::build::{Block, RawId, RawRef};
use tags::anim_keys::Kind;
use tags::anim_sample::flag_array_bytes;
use tags::anim_write::{SelectedChannels, animated_stream_selected, flag_set_selected, static_stream_selected};

use crate::structure::{block, int, resource_of};
use crate::{Error, Result, invalid};

/// A group member's length in the resource definition.
pub const MEMBER_LEN: u32 = 0x30;
/// Halo 2 graph header length.
const HEADER_LEN: usize = 0xbc;
const NODE_LEN: usize = 0x20;
/// Halo 2's sound reference (`jmad +0x14`: the reference, a flag word at
/// `+8`) and sound event (`animation +0x54`: i16 reference, i16 frame, the
/// marker's string ID).
const SOUND_REF_LEN: usize = 0xc;
const SOUND_EVENT_LEN: usize = 8;
const SCREEN_LEN: usize = 0x1c;
const ANIMATION_LEN: usize = 0x6c;
const MODE_LEN: usize = 0x14;
const CLASS_LEN: usize = 0x14;
const TYPE_LEN: usize = 0x34;
const ACTION_LEN: usize = 8;
const DAMAGE_LEN: usize = 0xc;
const TRANSITION_LEN: usize = 0x14;
const DESTINATION_LEN: usize = 0x14;
const RESOURCE_LEN: usize = 0x14;
const SUSPENSION_LEN: usize = 0x28;
const OBJECT_OVERLAY_LEN: usize = 0x14;
/// Halo 2 animation flag: the data is in the graph's resource.
const IN_RESOURCE: u16 = 0x10;
/// Every blob starts 16-aligned: codec 8 reads its frames with aligned loads
/// (h1-assets `models::jmad::STREAM_ALIGN`).
const STREAM_ALIGN: usize = 16;
/// The playback flags Halo 2 has (bits 0 to 6); Halo 3 adds bit 7,
/// `force_weapon_ik_on`.
const PLAYBACK_H2: u16 = 0x7f;
/// The frame event types Halo 2 has (0 `primary_keyframe` to 10
/// `body_impact`); Halo 3 adds 11, `left_back_foot`.
const FRAME_EVENT_H2: i64 = 10;

/// A skeleton node of the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphNode {
    pub name: String,
    pub next_sibling: i16,
    pub first_child: i16,
    pub parent: i16,
    /// Bit 0 primary model, 1 secondary, 2 local root, 3 left hand, 4 right
    /// hand, 5 left arm member: Halo 2's node flag bits.
    pub model_flags: u8,
    pub joint_flags: u8,
    pub base_vector: [f32; 3],
    pub vector_range: f32,
}

/// A blend (aim) screen: yaw and pitch per frame and frame counts, in
/// Halo 2's field order.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub label: String,
    /// Right yaw, left yaw (radians per frame).
    pub yaw: [f32; 2],
    /// Right, left frame counts.
    pub yaw_frames: [i16; 2],
    /// Down pitch, up pitch (radians per frame).
    pub pitch: [f32; 2],
    /// Down, up frame counts.
    pub pitch_frames: [i16; 2],
}

/// One stream's channels decoded: the nodes of each channel kind
/// (rotation, translation, scale) and, per channel, one value a frame
/// (one in all for a static stream). Rotations are unit `[x, y, z, w]`;
/// translations `[x, y, z, 0]`; scales `[s, 0, 0, 0]`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stream {
    /// The codec the stream was read from.
    pub codec: u8,
    pub channels: SelectedChannels,
    /// `values[kind][rank][frame]`.
    pub values: [Vec<Vec<[f32; 4]>>; 3],
}

impl Stream {
    /// The value of `node`'s channel `kind` at `frame` (the static stream's
    /// one value whatever the frame), if the stream drives it.
    pub fn value(&self, node: usize, kind: Kind, frame: usize) -> Option<[f32; 4]> {
        let k = kind_index(kind);
        let rank = self.channels[k].iter().position(|&n| n == node)?;
        let v = &self.values[k][rank];
        v.get(frame.min(v.len() - 1)).copied()
    }
}

/// One animation's data, decoded.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clip {
    pub frames: usize,
    pub nodes: usize,
    pub static_stream: Option<Stream>,
    pub animated_stream: Option<Stream>,
    /// The root movement, little-endian floats as Halo 2 reads them.
    pub movement: Vec<u8>,
}

impl Clip {
    /// A clip that drives no node: a codec 1 static stream of no channels
    /// (a header Halo 2's walk reads and finds nothing in), no animated
    /// stream, no movement. Every node stays at its rest pose.
    pub fn rest(frames: usize, nodes: usize) -> Clip {
        let still = Stream { codec: 1, ..Stream::default() };
        Clip { frames, nodes, static_stream: Some(still), animated_stream: None, movement: Vec::new() }
    }

    /// `node`'s channel at `frame`: the animated stream's value, else the
    /// static stream's (the engine applies the static stream first).
    pub fn value(&self, node: usize, kind: Kind, frame: usize) -> Option<[f32; 4]> {
        self.animated_stream
            .as_ref()
            .and_then(|s| s.value(node, kind, frame))
            .or_else(|| self.static_stream.as_ref().and_then(|s| s.value(node, kind, frame)))
    }
}

/// One animation record.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    pub name: String,
    pub weight: f32,
    pub loop_frame: i16,
    pub playback: u16,
    /// The blend screen index, if any.
    pub screen: Option<u8>,
    /// 0 base, 1 overlay, 2 replacement.
    pub kind: u8,
    /// 0 none, 1 dx dy, 2 dx dy dyaw, 3 dx dy dz dyaw.
    pub frame_info: u8,
    pub node_list_checksum: u32,
    pub parent: i16,
    pub next: i16,
    /// `(type, frame)` frame events.
    pub frame_events: Vec<(i16, i16)>,
    /// The sounds it plays, by the graph's [`Graph::sounds`].
    pub sound_events: Vec<SoundEvent>,
    pub clip: Clip,
}

/// A sound reference of the graph: the `snd!` and the flag word
/// (allow on player, left arm only, right arm only, first person only,
/// forward only, reverse only: the same six bits in both games).
#[derive(Debug, Clone, PartialEq)]
pub struct SoundRef {
    /// `None`: the reference names no sound.
    pub sound: Option<H3Id>,
    pub flags: u16,
}

/// A sound an animation plays on a frame: the graph's sound reference
/// `index`, the `frame`, and the attachment `marker` it plays at (empty: none).
#[derive(Debug, Clone, PartialEq)]
pub struct SoundEvent {
    pub index: i16,
    pub frame: i16,
    pub marker: String,
}

/// An action, overlay or damage region: a name and the animation it plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub label: String,
    pub graph: i16,
    pub animation: i16,
}

/// A death-and-damage entry: per direction, per region, an animation.
#[derive(Debug, Clone, PartialEq)]
pub struct Damage {
    pub label: String,
    pub directions: Vec<Vec<(i16, i16)>>,
}

/// A transition's destination.
#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub full_name: String,
    pub mode: String,
    pub state: String,
    /// `frame_event_link`, `unknown_d`, `index_a`, `index_b`.
    pub link: [u8; 4],
    pub graph: i16,
    pub animation: i16,
}

/// A transition out of a state.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub full_name: String,
    pub state: String,
    /// `unknown_8` (i16), `index_a`, `index_b`.
    pub unknown_8: i16,
    pub index: [u8; 2],
    pub destinations: Vec<Destination>,
}

/// A weapon type of the mode tree.
#[derive(Debug, Clone, PartialEq)]
pub struct WeaponType {
    pub label: String,
    pub actions: Vec<Action>,
    pub overlays: Vec<Action>,
    pub damage: Vec<Damage>,
    pub transitions: Vec<Transition>,
}

/// A weapon class of the mode tree.
#[derive(Debug, Clone, PartialEq)]
pub struct WeaponClass {
    pub label: String,
    pub types: Vec<WeaponType>,
    /// `(marker, attach to marker)`.
    pub ik: Vec<(String, String)>,
}

/// A mode of the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub label: String,
    pub classes: Vec<WeaponClass>,
    pub ik: Vec<(String, String)>,
}

/// A vehicle suspension entry (graph `+0x3c`, `0x28` each in both games): the
/// overlay that plays at the fraction a mass point at `marker` is compressed.
#[derive(Debug, Clone, PartialEq)]
pub struct Suspension {
    pub label: String,
    pub graph: i16,
    pub animation: i16,
    pub marker: String,
    pub mass_point_offset: f32,
    pub full_extension: f32,
    pub full_compression: f32,
    pub region: String,
    pub destroyed_offset: f32,
    pub destroyed_extension: f32,
    pub destroyed_compression: f32,
}

/// An object overlay (graph `+0x44`, `0x14` each in both games): an
/// animation an object function drives, by frame (`controls` 0) or scale (1).
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectOverlay {
    pub label: String,
    pub graph: i16,
    pub animation: i16,
    pub unknown_8: i16,
    pub controls: u16,
    /// The object function (export name) that drives it.
    pub function: String,
    pub unknown_10: u32,
}

/// A Halo 3 animation graph read whole.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Graph {
    pub path: String,
    pub nodes: Vec<GraphNode>,
    pub screens: Vec<Screen>,
    /// The sound references the animations' [`SoundEvent`]s index.
    pub sounds: Vec<SoundRef>,
    pub animations: Vec<Animation>,
    pub modes: Vec<Mode>,
    /// `(weapon name, weapon class)`.
    pub weapons: Vec<(String, String)>,
    /// The left arm's nodes; every other node is on the right mask.
    pub left_arm: Vec<usize>,
    /// Vehicle suspension entries and object overlays (wheels, rotors,
    /// flaps, barrels); each names an animation of this graph.
    pub suspension: Vec<Suspension>,
    pub object_overlays: Vec<ObjectOverlay>,
    /// What Halo 2 has no place for, each named.
    pub losses: Vec<String>,
}

impl Graph {
    /// The object functions the overlays name, each once, in order.
    pub fn overlay_functions(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for o in &self.object_overlays {
            if !o.function.is_empty() && !out.contains(&o.function) {
                out.push(o.function.clone());
            }
        }
        out
    }
}

/// Whether an overlay or suspension entry's animation is one of this graph's
/// (graph index -1 or 0 with the animation in range): the inherited graphs
/// are not carried, so an entry into one cannot be kept.
pub fn own_animation(graph: i16, animation: i16, count: usize) -> bool {
    graph <= 0 && animation >= 0 && (animation as usize) < count
}

/// A mode tree entry's `(graph, animation)` as the written graph keeps it:
/// the graph is not carried with an inheritance list, so only an entry into
/// this graph stays (graph `-1`; graph 0 where the list is empty, which can
/// only mean this graph). `None` for an entry into an inherited graph:
/// Halo 2 resolves such a clip through the list and has no parent to read.
pub fn own_ref(graph: i16, animation: i16, inherits: usize) -> Option<(i16, i16)> {
    (graph < 0 || (graph == 0 && inherits == 0)).then_some((-1, animation))
}

fn kind_index(kind: Kind) -> usize {
    match kind {
        Kind::Rotation => 0,
        Kind::Translation => 1,
        Kind::Scale => 2,
    }
}

fn sid<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<String> {
    let id = int(s, name)? as u32;
    if id == 0 {
        return Ok(String::new());
    }
    m.string_id(id)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("{} {name}: string id {id:#x} not in the map's table", s.def.name)))
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    s.float(name).ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

fn actions<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<Vec<Action>> {
    block(s, name)?
        .iter()
        .map(|a| {
            Ok(Action {
                label: sid(m, a, "label")?,
                graph: int(a, "graph_index")? as i16,
                animation: int(a, "animation_index")? as i16,
            })
        })
        .collect()
}

fn ik<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<Vec<(String, String)>> {
    block(s, name)?
        .iter()
        .map(|k| Ok((sid(m, k, "marker")?, sid(m, k, "attach_to_marker")?)))
        .collect()
}

/// Reads the graph `id` of `set`, every animation decoded and every
/// inherited animation the mode tree names appended ([`flatten`]).
pub fn read<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id) -> Result<Graph> {
    read_in(set, id, &mut Vec::new())
}

/// [`read`] with the graphs being read above this one (an inheritance
/// cycle is refused where it closes).
fn read_in<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, stack: &mut Vec<H3Id>) -> Result<Graph> {
    stack.push(id);
    let g = read_graph(set, id, stack);
    stack.pop();
    g
}

/// What a Halo 3 sound event's `sound_index` means for a graph with `count`
/// sound references.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SoundEventKind {
    /// It names one of the references.
    Plays,
    /// -1: the event has no sound set, and Halo 3 plays none (every retail
    /// one is frame 0 or a frame with no marker: an authoring leftover).
    NoSound,
    /// A reference the graph does not have.
    PastReferences,
}

/// Classifies a sound event's `sound_index` ([`SoundEventKind`]).
pub(crate) fn sound_event_kind(index: i64, count: usize) -> SoundEventKind {
    if index == -1 {
        SoundEventKind::NoSound
    } else if (0..count as i64).contains(&index) {
        SoundEventKind::Plays
    } else {
        SoundEventKind::PastReferences
    }
}

fn read_graph<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, stack: &mut Vec<H3Id>) -> Result<Graph> {
    let path = set
        .main
        .tag_name(id)
        .ok_or_else(|| invalid("the animation graph has no name"))?
        .to_owned();
    let tag = set.main.read_typed(id)?;
    let r = &tag.root;
    let m = &set.main;
    let mut g = Graph { path: path.clone(), ..Graph::default() };
    let mut losses: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut lose = |what: &'static str, n: usize| {
        if n > 0 {
            *losses.entry(what).or_default() += n;
        }
    };

    for n in block(r, "skeleton_nodes")? {
        let v = n.floats("base_vector").and_then(|f| f.try_into().ok());
        g.nodes.push(GraphNode {
            name: sid(m, n, "name")?,
            next_sibling: int(n, "next_sibling_node_index")? as i16,
            first_child: int(n, "first_child_node_index")? as i16,
            parent: int(n, "parent_node_index")? as i16,
            model_flags: int(n, "model_flags")? as u8,
            joint_flags: int(n, "node_joint_flags")? as u8,
            base_vector: v.ok_or_else(|| invalid(format!("{path}: a node has no base vector")))?,
            vector_range: float(n, "vector_range")?,
        });
        lose("node z positions", usize::from(n.float("z_position").is_some_and(|z| z != 0.0)));
    }
    let nodes = g.nodes.len();
    if nodes == 0 || nodes > 255 {
        return Err(Error::Unsupported(format!("{path}: {nodes} nodes")));
    }
    for s in block(r, "blend_screens")? {
        g.screens.push(Screen {
            label: sid(m, s, "label")?,
            yaw: [float(s, "right_yaw_per_frame")?, float(s, "left_yaw_per_frame")?],
            yaw_frames: [int(s, "right_frame_count")? as i16, int(s, "left_frame_count")? as i16],
            pitch: [float(s, "down_pitch_per_frame")?, float(s, "up_pitch_per_frame")?],
            pitch_frames: [int(s, "down_pitch_frame_count")? as i16, int(s, "up_pitch_frame_count")? as i16],
        });
    }
    for x in block(r, "sound_references")? {
        let sound = x.tag_ref("sound").map(|t| t.datum).filter(|d| !d.is_none());
        g.sounds.push(SoundRef { sound, flags: int(x, "flags")? as u16 });
    }
    lose("effect references", block(r, "effect_references")?.len());
    lose("foot markers", block(r, "foot_markers")?.len());
    let mut entries = Vec::new();
    for e in block(r, "inheritance_list")? {
        let id = e.tag_ref("inherited_graph").map(|t| t.datum).filter(|d| !d.is_none());
        let map = block(e, "node_map")?.iter().map(|n| int(n, "local_node").map(|v| v as i16)).collect::<Result<Vec<_>>>()?;
        lose(
            "inheritance flags and root z offsets (an inherited clip's root is carried as it is)",
            usize::from(int(e, "inheritance_flags")? != 0 || float(e, "root_z_offset")? != 0.0),
        );
        entries.push(Inherit { id, map });
    }
    lose("additional node data entries", block(r, "additional_node_data")?.len());

    let mut members: Vec<(usize, usize)> = Vec::new();
    let mut at_rest: Vec<usize> = Vec::new();
    for (i, a) in block(r, "animations")?.iter().enumerate() {
        let name = sid(m, a, "name")?;
        let frames = int(a, "frame_count")?;
        if frames <= 0 {
            return Err(Error::Unsupported(format!("{path}: {name} has {frames} frames")));
        }
        // A cinematic graph can hold a clip made for an earlier skeleton,
        // which Halo 3 can't lay on this one. The other clips still convert.
        let skeleton_differs = int(a, "node_count")? as usize != nodes;
        if skeleton_differs {
            lose("clips of another skeleton's node count (left at the rest pose)", 1);
        }
        let screen = int(a, "blend_screen_index")?;
        let screen = match screen {
            -1 => None,
            s if (0..g.screens.len() as i64).contains(&s) => Some(s as u8),
            s => return Err(invalid(format!("{path}: {name} names blend screen {s} of {}", g.screens.len()))),
        };
        let playback = int(a, "playback_flags")? as u16;
        lose("playback flag force_weapon_ik_on", usize::from(playback & !PLAYBACK_H2 != 0));
        let mut frame_events = Vec::new();
        for e in block(a, "frame_events")? {
            let ty = int(e, "type")?;
            if ty > FRAME_EVENT_H2 {
                lose("frame events of Halo 3's own types (left_back_foot)", 1);
                continue;
            }
            frame_events.push((ty as i16, int(e, "frame")? as i16));
        }
        let mut sound_events = Vec::new();
        for e in block(a, "sound_events")? {
            let index = int(e, "sound_index")?;
            match sound_event_kind(index, g.sounds.len()) {
                SoundEventKind::Plays => {}
                // Halo 3 plays nothing for an event whose sound is -1 (an authoring leftover: the
                // marker is none too), so nothing is lost.
                SoundEventKind::NoSound => continue,
                SoundEventKind::PastReferences => {
                    lose("sound events naming no sound reference", 1);
                    continue;
                }
            }
            sound_events.push(SoundEvent {
                index: index as i16,
                frame: int(e, "frame")? as i16,
                marker: sid(m, e, "marker_name")?,
            });
        }
        lose("effect events", block(a, "effect_events")?.len());
        lose("dialogue events", block(a, "dialogue_events")?.len());
        lose("object-space parent nodes", block(a, "object_space_parent_nodes")?.len());
        lose("foot tracking entries", block(a, "foot_tracking")?.len());
        let group = int(a, "resource_group_index")?;
        let member = int(a, "resource_group_member_index")?;
        if group < 0 || member < 0 {
            return Err(invalid(format!("{path}: {name} has no resource member")));
        }
        members.push((group as usize, member as usize));
        if skeleton_differs {
            at_rest.push(i);
        }
        g.animations.push(Animation {
            name,
            weight: float(a, "weight")?,
            loop_frame: int(a, "loop_frame_index")? as i16,
            playback: playback & PLAYBACK_H2,
            screen,
            kind: int(a, "animation_type")? as u8,
            frame_info: int(a, "frame_info_type")? as u8,
            node_list_checksum: int(a, "node_list_checksum")? as u32,
            parent: int(a, "parent_animation_index")? as i16,
            next: int(a, "next_animation_index")? as i16,
            frame_events,
            sound_events,
            clip: Clip { frames: frames as usize, nodes, ..Clip::default() },
        });
        if g.animations[i].kind > 2 {
            return Err(Error::Unsupported(format!("{path}: animation type {}", g.animations[i].kind)));
        }
    }

    for md in block(r, "modes")? {
        lose("foot defaults", block(md, "foot_defaults")?.len());
        let mut classes = Vec::new();
        for c in block(md, "weapon_classes")? {
            let mut types = Vec::new();
            for t in block(c, "weapon_types")? {
                let mut damage = Vec::new();
                for d in block(t, "death_and_damage")? {
                    let mut directions = Vec::new();
                    for dir in block(d, "directions")? {
                        directions.push(
                            block(dir, "regions")?
                                .iter()
                                .map(|x| Ok((int(x, "graph_index")? as i16, int(x, "animation_index")? as i16)))
                                .collect::<Result<Vec<_>>>()?,
                        );
                    }
                    damage.push(Damage { label: sid(m, d, "label")?, directions });
                }
                let mut transitions = Vec::new();
                for x in block(t, "transitions")? {
                    let mut destinations = Vec::new();
                    for d in block(x, "destinations")? {
                        destinations.push(Destination {
                            full_name: sid(m, d, "full_name")?,
                            mode: sid(m, d, "mode_name")?,
                            state: sid(m, d, "state_name")?,
                            link: [
                                int(d, "frame_event_link")? as u8,
                                int(d, "unknown_d")? as u8,
                                int(d, "index_a")? as u8,
                                int(d, "index_b")? as u8,
                            ],
                            graph: int(d, "graph_index")? as i16,
                            animation: int(d, "animation_index")? as i16,
                        });
                    }
                    transitions.push(Transition {
                        full_name: sid(m, x, "full_name")?,
                        state: sid(m, x, "state_name")?,
                        unknown_8: int(x, "unknown_8")? as i16,
                        index: [int(x, "index_a")? as u8, int(x, "index_b")? as u8],
                        destinations,
                    });
                }
                types.push(WeaponType {
                    label: sid(m, t, "label")?,
                    actions: actions(m, t, "actions")?,
                    overlays: actions(m, t, "overlays")?,
                    damage,
                    transitions,
                });
            }
            classes.push(WeaponClass { label: sid(m, c, "label")?, types, ik: ik(m, c, "weapon_ik")? });
        }
        g.modes.push(Mode { label: sid(m, md, "label")?, classes, ik: ik(m, md, "mode_ik")? });
    }
    let animation_count = g.animations.len();
    for e in block(r, "vehicle_suspension")? {
        let x = Suspension {
            label: sid(m, e, "label")?,
            graph: int(e, "graph_index")? as i16,
            animation: int(e, "animation_index")? as i16,
            marker: sid(m, e, "marker_name")?,
            mass_point_offset: float(e, "mass_point_offset")?,
            full_extension: float(e, "full_extension_ground_depth")?,
            full_compression: float(e, "full_compression_ground_depth")?,
            region: sid(m, e, "region_name")?,
            destroyed_offset: float(e, "destroyed_mass_point_offset")?,
            destroyed_extension: float(e, "destroyed_expression_ground_depth")?,
            destroyed_compression: float(e, "destroyed_compression_ground_depth")?,
        };
        if own_animation(x.graph, x.animation, animation_count) {
            g.suspension.push(x);
        } else {
            lose("vehicle suspension entries of another graph", 1);
        }
    }
    for e in block(r, "object_overlays")? {
        let x = ObjectOverlay {
            label: sid(m, e, "label")?,
            graph: int(e, "graph_index")? as i16,
            animation: int(e, "animation_index")? as i16,
            unknown_8: int(e, "unknown_8")? as i16,
            controls: int(e, "function_controls")? as u16,
            function: sid(m, e, "function")?,
            unknown_10: int(e, "unknown_10")? as u32,
        };
        if own_animation(x.graph, x.animation, animation_count) {
            g.object_overlays.push(x);
        } else {
            lose("object overlays of another graph", 1);
        }
    }
    for w in block(r, "weapon_list")? {
        g.weapons.push((sid(m, w, "weapon_name")?, sid(m, w, "weapon_class")?));
    }
    let left: Vec<u32> = (0..8).map(|k| int(r, &format!("left_arm_nodes_{k}"))).collect::<Result<Vec<_>>>()?.into_iter().map(|v| v as u32).collect();
    g.left_arm = (0..nodes).filter(|&n| left[n / 32] >> (n % 32) & 1 != 0).collect();

    // The data, one resource group at a time.
    let groups: Vec<u32> = block(r, "tag_resource_groups")?
        .iter()
        .map(|x| int(x, "zone_asset_datum").map(|d| d as u32))
        .collect::<Result<_>>()?;
    let mut by_group: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in &at_rest {
        g.animations[i].clip = Clip::rest(g.animations[i].clip.frames, nodes);
        g.animations[i].frame_info = 0;
    }
    for (i, &(group, _)) in members.iter().enumerate().filter(|(i, _)| !at_rest.contains(i)) {
        by_group.entry(group).or_default().push(i);
    }
    let zone = set.main.zone()?;
    let play = set.main.play()?;
    // Recover only a wholly stripped graph: every group's slot vacant, or
    // its own with the definition here and both pages left out. A bad datum,
    // a mixed set or a wrong owner still fails the normal read.
    let stripped = groups.iter().all(|&d| {
        d != u32::MAX
            && zone.resources.get((d & 0xffff) as usize).is_some_and(|e| {
                e.is_vacant()
                    || (e.parent == id && e.salt == (d >> 16) as u16 && e.stripped_animation(&zone, &play))
            })
    });
    let mut recovered = Vec::new();
    let stripped_tag = stripped.then_some(tag);
    for (group, animations) in by_group {
        let datum = *groups
            .get(group)
            .ok_or_else(|| invalid(format!("{path}: resource group {group} of {}", groups.len())))?;
        let res = if let (Some(local), Some(disc)) = (&stripped_tag, &set.resources) {
            if !disc.has_animation(&path) {
                lose("clips with no data in any map (left at the rest pose)", animations.len());
                for i in animations {
                    g.animations[i].clip = Clip::rest(g.animations[i].clip.frames, nodes);
                    g.animations[i].frame_info = 0;
                }
                continue;
            }
            let candidates = disc.animation_group(&path, local, group)?;
            let data = indexed_group(&path, group, &candidates)?;
            let sources = candidates.iter().map(|r| r.0.as_str()).collect::<Vec<_>>().join(", ");
            recovered.push(format!("empty animation resource {}: exact disc members from {sources}", datum & 0xffff));
            data
        } else {
            let index = resource_of(&zone, id, datum, "animation group")?;
            set.read_resource(&zone, &play, index)?
        };
        for i in animations {
            let a = &mut g.animations[i];
            let what = format!("{path}: {}", a.name);
            let (frames, node_count, blob) = member(&res, members[i].1, &what)?;
            if frames != a.clip.frames || node_count != nodes {
                return Err(invalid(format!(
                    "{what}: member has {frames} frames and {node_count} nodes, the record {} and {nodes}",
                    a.clip.frames
                )));
            }
            match decode_member(&blob.header, &blob.data, nodes, frames, &what) {
                Ok(clip) => a.clip = clip,
                // A clip of a codec not carried (uncompressed or pill data:
                // the morph clips) is named and left at the rest pose; the
                // graph's other clips (an inherited graph's weapon idles)
                // still convert.
                Err(Error::Unsupported(_)) => {
                    lose("clips of uncompressed or pill data (left at the rest pose)", 1);
                    a.clip = Clip::rest(frames, nodes);
                    a.frame_info = 0;
                }
                Err(e) => return Err(e),
            }
        }
    }
    flatten(&mut |id: H3Id, stack: &mut Vec<H3Id>| read_in(set, id, stack), &mut g, entries, stack, &mut lose)?;
    g.losses = losses.into_iter().map(|(what, n)| format!("{n} {what}")).collect();
    g.losses.extend(recovered);
    Ok(g)
}

/// The clips of the graph `id` called `names`, and the names of its bones,
/// with nothing of the graphs it stands on. `None` for a clip it hasn't.
pub(crate) fn read_clips<R: Read + Seek, const N: usize>(
    set: &mut MapSet<R>,
    id: H3Id,
    names: [&str; N],
) -> Result<(Vec<String>, [Option<Clip>; N])> {
    let path = set.main.tag_name(id).unwrap_or_default().to_owned();
    let root = set.main.read_typed(id)?.root;
    let bones = block(&root, "skeleton_nodes")?.iter().map(|n| sid(&set.main, n, "name")).collect::<Result<Vec<_>>>()?;
    let groups = block(&root, "tag_resource_groups")?;
    let (zone, play) = (set.main.zone()?, set.main.play()?);
    let mut out = [const { None }; N];
    for a in block(&root, "animations")? {
        let name = sid(&set.main, a, "name")?;
        let Some(at) = names.iter().position(|n| *n == name) else { continue };
        let what = format!("{path}: {name}");
        let group = usize::try_from(int(a, "resource_group_index")?).ok().and_then(|g| groups.get(g));
        let group = group.ok_or_else(|| invalid(format!("{what} has no resource group")))?;
        let k = usize::try_from(int(a, "resource_group_member_index")?)
            .map_err(|_| invalid(format!("{what} has no resource member")))?;
        let index = resource_of(&zone, id, int(group, "zone_asset_datum")? as u32, "animation group")?;
        let res = set.read_resource(&zone, &play, index)?;
        let (frames, nodes, blob) = member(&res, k, &what)?;
        if nodes != bones.len() {
            return Err(invalid(format!("{what} is for {nodes} bones of {}", bones.len())));
        }
        out[at] = Some(decode_member(&blob.header, &blob.data, nodes, frames, &what)?);
    }
    Ok((bones, out))
}

/// Compare only the referenced members. The rest of the page can contain
/// unrelated assets, and packed member addresses are local to each map.
pub(crate) fn indexed_group(path: &str, group: usize, rows: &[(String, ResourceData)]) -> Result<ResourceData> {
    let Some((first, rest)) = rows.split_first() else {
        return Err(invalid(format!("{path}: no exact disc match for empty animation group {group}")));
    };
    let count = first.1.block(first.1.root)?.0 as usize;
    if count == 0 || count > first.1.definition.len() / MEMBER_LEN as usize {
        return Err(invalid(format!("{path}: invalid animation group {group} member count {count}")));
    }
    for other in rest {
        let mismatch = || invalid(format!(
            "{path}: ambiguous animation group {group}: {} and {} disagree", first.0, other.0
        ));
        if other.1.block(other.1.root)?.0 as usize != count {
            return Err(mismatch());
        }
        for i in 0..count {
            let (_, _, a) = member(&first.1, i, &first.0)?;
            let (_, _, b) = member(&other.1, i, &other.0)?;
            if a.header != b.header || a.data != b.data {
                return Err(mismatch());
            }
        }
    }
    Ok(first.1.clone())
}

/// One inheritance list entry: the inherited graph, if it names one, and
/// its node map (the child's node for each of the parent's).
pub struct Inherit {
    pub id: Option<H3Id>,
    pub map: Vec<i16>,
}

/// An inherited graph read, with each of its nodes' place in the child.
struct Parent {
    graph: Graph,
    nodes: Vec<Option<usize>>,
}

struct Flatten {
    entries: Vec<Inherit>,
    /// Per entry: not read yet, read and failed, read.
    parents: Vec<Option<Option<Parent>>>,
    /// `(entry, animation)` of a parent -> its index here, if it was kept.
    added: BTreeMap<(usize, usize), Option<i16>>,
}

pub type Lose<'a> = &'a mut dyn FnMut(&'static str, usize);
/// Reads an inherited graph, given the graphs being read above it.
pub type Load<'a> = &'a mut dyn FnMut(H3Id, &mut Vec<H3Id>) -> Result<Graph>;

/// The graph and animation of every mode tree entry.
fn visit(modes: &mut [Mode], f: &mut dyn FnMut(&mut i16, &mut i16)) {
    for ty in modes.iter_mut().flat_map(|m| m.classes.iter_mut()).flat_map(|c| c.types.iter_mut()) {
        for a in ty.actions.iter_mut().chain(ty.overlays.iter_mut()) {
            f(&mut a.graph, &mut a.animation);
        }
        for (graph, animation) in ty.damage.iter_mut().flat_map(|d| d.directions.iter_mut().flatten()) {
            f(graph, animation);
        }
        for d in ty.transitions.iter_mut().flat_map(|t| t.destinations.iter_mut()) {
            f(&mut d.graph, &mut d.animation);
        }
    }
}

/// Points every mode tree entry at an animation of this graph. An entry
/// into an inherited graph names the inherited graph's animation, which is
/// appended here (nodes mapped onto this skeleton by name, then by the
/// entry's node map) with the animations it links to; Halo 2 resolves such
/// a clip through a list the converted graph does not carry. An entry that
/// cannot be carried is written as no animation and counted.
pub fn flatten(
    load: Load<'_>,
    g: &mut Graph,
    entries: Vec<Inherit>,
    stack: &mut Vec<H3Id>,
    lose: Lose<'_>,
) -> Result<()> {
    let inherits = entries.len();
    let mut modes = std::mem::take(&mut g.modes);
    let mut wanted: Vec<(i16, i16)> = Vec::new();
    visit(&mut modes, &mut |graph, animation| {
        if own_ref(*graph, *animation, inherits).is_none() && *animation >= 0 && !wanted.contains(&(*graph, *animation)) {
            wanted.push((*graph, *animation));
        }
    });
    let mut f = Flatten { parents: entries.iter().map(|_| None).collect(), entries, added: BTreeMap::new() };
    let mut resolved: BTreeMap<(i16, i16), Option<i16>> = BTreeMap::new();
    for (graph, animation) in wanted {
        let at = usize::try_from(graph).ok().filter(|&k| k < inherits);
        let now = at.and_then(|k| pull(load, g, &mut f, stack, k, animation as usize, lose));
        resolved.insert((graph, animation), now);
    }
    visit(&mut modes, &mut |graph, animation| match own_ref(*graph, *animation, inherits) {
        Some(r) => (*graph, *animation) = r,
        None => {
            let now = resolved.get(&(*graph, *animation)).copied().flatten();
            if now.is_none() && *animation >= 0 {
                lose("mode tree entries of an inherited graph (no animation)", 1);
            }
            (*graph, *animation) = (-1, now.unwrap_or(-1));
        }
    });
    g.modes = modes;
    Ok(())
}

/// Reads inherited graph `k` once and maps its nodes onto `g`'s by name
/// (else by the entry's node map); `None` where it cannot be had.
fn parent<'a>(
    load: Load<'_>,
    g: &Graph,
    f: &'a mut Flatten,
    stack: &mut Vec<H3Id>,
    k: usize,
    lose: Lose<'_>,
) -> Option<&'a Parent> {
    if f.parents[k].is_none() {
        let got = match f.entries[k].id {
            None => {
                lose("inherited graphs that name no tag", 1);
                None
            }
            Some(id) if stack.contains(&id) => {
                lose("inheritance cycles", 1);
                None
            }
            Some(id) => match load(id, stack) {
                Ok(p) => {
                    let map = &f.entries[k].map;
                    let usable = map.len() == p.nodes.len();
                    let nodes = p
                        .nodes
                        .iter()
                        .enumerate()
                        .map(|(n, node)| {
                            g.nodes.iter().position(|c| c.name == node.name).or_else(|| {
                                usable.then(|| map[n]).and_then(|m| usize::try_from(m).ok()).filter(|&m| m < g.nodes.len())
                            })
                        })
                        .collect();
                    Some(Parent { graph: p, nodes })
                }
                Err(_) => {
                    lose("inherited graphs that could not be read", 1);
                    None
                }
            },
        };
        f.parents[k] = Some(got);
    }
    f.parents[k].as_ref().and_then(Option::as_ref)
}

/// Appends animation `j` of inherited graph `k` to `g` (once) and the
/// animations it links to; its index in `g`.
fn pull(
    load: Load<'_>,
    g: &mut Graph,
    f: &mut Flatten,
    stack: &mut Vec<H3Id>,
    k: usize,
    j: usize,
    lose: Lose<'_>,
) -> Option<i16> {
    if let Some(&at) = f.added.get(&(k, j)) {
        return at;
    }
    let (mut anim, screen) = {
        let p = parent(load, g, f, stack, k, lose)?;
        let Some(a) = p.graph.animations.get(j) else {
            lose("mode tree entries past an inherited graph's animations", 1);
            return None;
        };
        let mut anim = a.clone();
        let (clip, dropped) = remap_clip(&a.clip, &p.nodes, g.nodes.len());
        lose("inherited animation channels on nodes the child lacks", dropped);
        anim.clip = clip;
        // Its sounds are the parent graph's references: carried into this
        // graph's own list.
        for e in &mut anim.sound_events {
            let r = p.graph.sounds[e.index as usize].clone();
            e.index = match g.sounds.iter().position(|x| *x == r) {
                Some(i) => i as i16,
                None => {
                    g.sounds.push(r);
                    g.sounds.len() as i16 - 1
                }
            };
        }
        (anim, a.screen.map(|s| p.graph.screens[usize::from(s)].clone()))
    };
    let screen = match screen {
        None => None,
        Some(s) => match g.screens.iter().position(|x| *x == s) {
            Some(i) => Some(i as u8),
            None if g.screens.len() < 255 => {
                g.screens.push(s);
                Some(g.screens.len() as u8 - 1)
            }
            None => {
                lose("inherited animations over 255 blend screens", 1);
                f.added.insert((k, j), None);
                return None;
            }
        },
    };
    anim.screen = screen;
    if let Some(own) = g.animations.iter().find(|a| a.node_list_checksum != 0) {
        anim.node_list_checksum = own.node_list_checksum;
    }
    let what = format!("{}: inherited {}", g.path, anim.name);
    match encode(&anim.clip, anim.screen.is_some(), &what) {
        Ok((blob, ..)) if blob.len() <= ANIMATION_BLOB_MAX && g.animations.len() < i16::MAX as usize => {}
        Ok((blob, ..)) if blob.len() > ANIMATION_BLOB_MAX => {
            lose("inherited animations over the animation cache bound (ANIMATION_BLOB_MAX)", 1);
            f.added.insert((k, j), None);
            return None;
        }
        Ok(_) => {
            lose("inherited animations over the 32767 limit", 1);
            f.added.insert((k, j), None);
            return None;
        }
        Err(_) => {
            lose("inherited animations that could not be written", 1);
            f.added.insert((k, j), None);
            return None;
        }
    }
    let (link_parent, link_next) = (anim.parent, anim.next);
    anim.parent = -1;
    anim.next = -1;
    let index = g.animations.len();
    g.animations.push(anim);
    f.added.insert((k, j), Some(index as i16));
    let mut link = |l: i16| usize::try_from(l).ok().and_then(|l| pull(load, g, f, stack, k, l, lose)).unwrap_or(-1);
    let (p, n) = (link(link_parent), link(link_next));
    g.animations[index].parent = p;
    g.animations[index].next = n;
    Some(index as i16)
}

/// A clip with each channel moved to its node's place (`nodes[n]`) in a
/// skeleton of `count` nodes, and the number of channels with none. A node
/// the clip does not drive stays at its rest pose.
pub fn remap_clip(clip: &Clip, nodes: &[Option<usize>], count: usize) -> (Clip, usize) {
    let mut dropped = 0;
    let mut stream = |s: &Option<Stream>| {
        s.as_ref().map(|s| {
            let mut out = Stream { codec: s.codec, ..Stream::default() };
            for k in 0..3 {
                let mut pairs: Vec<(usize, &Vec<[f32; 4]>)> = Vec::new();
                for (rank, &n) in s.channels[k].iter().enumerate() {
                    match nodes.get(n).copied().flatten() {
                        Some(m) => pairs.push((m, &s.values[k][rank])),
                        None => dropped += 1,
                    }
                }
                pairs.sort_by_key(|p| p.0);
                pairs.dedup_by_key(|p| p.0);
                out.channels[k] = pairs.iter().map(|p| p.0).collect();
                out.values[k] = pairs.iter().map(|p| p.1.clone()).collect();
            }
            out
        })
    };
    let static_stream = stream(&clip.static_stream);
    let animated_stream = stream(&clip.animated_stream);
    (Clip { frames: clip.frames, nodes: count, static_stream, animated_stream, movement: clip.movement.clone() }, dropped)
}

/// A group member's size fields and blob.
pub struct MemberBlob {
    /// The member's 0x30 bytes.
    pub header: Vec<u8>,
    pub data: Vec<u8>,
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Member `k` of a group resource: its frame count, node count and blob.
fn member(res: &ResourceData, k: usize, what: &str) -> Result<(usize, usize, MemberBlob)> {
    let (count, target) = res.block(res.root)?;
    if k >= count as usize {
        return Err(invalid(format!("{what}: member {k} of a group of {count}")));
    }
    let base = ResourceData::definition_offset(target.ok_or_else(|| invalid(format!("{what}: empty group")))?)?;
    let at = base + MEMBER_LEN * k as u32;
    let header = res.bytes(Target::Definition(at), MEMBER_LEN as usize)?.to_vec();
    let size = be32(&header, 0x1c) as usize;
    let data_at = res
        .target(at + 0x28)
        .ok_or_else(|| invalid(format!("{what}: member data has no fixup")))?;
    let data = res.bytes(data_at, size)?.to_vec();
    let frames = be16(&header, 8) as i16;
    if frames <= 0 {
        return Err(invalid(format!("{what}: member has {frames} frames")));
    }
    Ok((frames as usize, header[0xa] as usize, MemberBlob { header, data }))
}

/// Decodes one member's blob: `header` the member's 0x30 bytes, `blob` its
/// data. Order: static stream, uncompressed stream (none on retail data),
/// animated stream, static flag set, animated flag set, movement.
pub fn decode_member(header: &[u8], blob: &[u8], nodes: usize, frames: usize, what: &str) -> Result<Clip> {
    if header.len() < 0x1c {
        return Err(invalid(format!("{what}: member header of {} bytes", header.len())));
    }
    let static_flags = usize::from(header[0xc]);
    let animated_flags = usize::from(header[0xd]);
    let movement = usize::from(be16(header, 0xe));
    let pill = be16(header, 0x10);
    let static_size = usize::from(be16(header, 0x12));
    let uncompressed = be32(header, 0x14) as usize;
    let animated_size = be32(header, 0x18) as usize;
    if uncompressed != 0 || pill != 0 {
        return Err(Error::Unsupported(format!(
            "{what}: uncompressed ({uncompressed} bytes) or pill ({pill}) data"
        )));
    }
    let a = flag_array_bytes(nodes);
    let flags_at = static_size + uncompressed + animated_size;
    let end = flags_at + static_flags + animated_flags + movement;
    if blob.len() < end || static_flags < 3 * a && static_size != 0 || animated_flags < 3 * a && animated_size != 0 {
        return Err(invalid(format!("{what}: member sizes reach {end:#x} of a {:#x}-byte blob", blob.len())));
    }
    let stream = |at: usize, len: usize, flags: usize| -> Result<Option<Stream>> {
        if len == 0 {
            return Ok(None);
        }
        decode_stream(&blob[at..at + len], &blob[flags..flags + 3 * a], nodes, frames, what).map(Some)
    };
    let static_stream = stream(0, static_size, flags_at)?;
    let animated_stream = stream(static_size + uncompressed, animated_size, flags_at + static_flags)?;
    let mv = &blob[flags_at + static_flags + animated_flags..end];
    if mv.len() % 4 != 0 {
        return Err(invalid(format!("{what}: {} bytes of movement", mv.len())));
    }
    let movement = mv.chunks_exact(4).flat_map(|w| [w[3], w[2], w[1], w[0]]).collect();
    Ok(Clip { frames, nodes, static_stream, animated_stream, movement })
}

/// The channels of a big-endian flag set: per kind, `nodes` bits in
/// big-endian words, node `n` at bit `n % 32` of word `n / 32`.
pub fn channels(flags: &[u8], nodes: usize) -> SelectedChannels {
    let a = flag_array_bytes(nodes);
    std::array::from_fn(|k| (0..nodes).filter(|&n| be32(flags, k * a + 4 * (n / 32)) >> (n % 32) & 1 != 0).collect())
}

/// A big-endian stream reader with bounds checks.
struct Reader<'a> {
    b: &'a [u8],
    what: &'a str,
}

impl Reader<'_> {
    fn get(&self, at: usize, len: usize) -> Result<&[u8]> {
        self.b
            .get(at..at.saturating_add(len))
            .ok_or_else(|| invalid(format!("{}: stream read at {at:#x} past its {:#x} bytes", self.what, self.b.len())))
    }
    fn u32(&self, at: usize) -> Result<u32> {
        Ok(be32(self.get(at, 4)?, 0))
    }
    fn u16(&self, at: usize) -> Result<u16> {
        Ok(be16(self.get(at, 2)?, 0))
    }
    fn f32s<const N: usize>(&self, at: usize) -> Result<[f32; N]> {
        let b = self.get(at, 4 * N)?;
        Ok(std::array::from_fn(|k| f32::from_bits(be32(b, 4 * k))))
    }
    /// Four i16, as read (not yet normalised).
    fn q(&self, at: usize) -> Result<[f32; 4]> {
        let b = self.get(at, 8)?;
        Ok(std::array::from_fn(|k| f32::from(be16(b, 2 * k) as i16)))
    }
}

fn normalize(q: [f32; 4], what: &str) -> Result<[f32; 4]> {
    let l = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !(l > 0.0) || !l.is_finite() {
        return Err(invalid(format!("{what}: a rotation of length {l}")));
    }
    Ok(q.map(|x| x / l))
}

/// Where a keyframe channel's value is at `frame`: the index of its key at
/// or before the frame (`first + lo`), that key's time, and the next key's
/// time when the frame is strictly between two keys. Before the first key
/// the first is held, past the last the last (as `tags::anim_sample`).
fn key(r: &Reader<'_>, words: usize, times: usize, width: usize, rank: usize, frame: usize) -> Result<(usize, usize, Option<usize>)> {
    let w = r.u32(words + 4 * rank)? as usize;
    let (count, first) = (w & 0xfff, w >> 12);
    if count == 0 {
        return Err(invalid(format!("{}: a keyframe channel with no keys", r.what)));
    }
    let at = |k: usize| -> Result<usize> {
        let o = times + (first + k) * width;
        Ok(if width == 1 { usize::from(r.get(o, 1)?[0]) } else { usize::from(r.u16(o)?) })
    };
    let (mut lo, mut hi) = (0usize, count);
    while hi > lo + 1 {
        let mid = (lo + hi) / 2;
        if at(mid)? <= frame {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let t_lo = at(lo)?;
    let t_hi = if t_lo < frame && lo + 1 < count { Some(at(lo + 1)?).filter(|&t| t > frame) } else { None };
    Ok((first + lo, t_lo, t_hi))
}

/// One stream decoded: codecs 1 (static), 2 and 8 (float rotations), 3
/// (i16 rotations) and 4 to 7 (keyframes, byte or word times).
pub fn decode_stream(b: &[u8], flags: &[u8], nodes: usize, frames: usize, what: &str) -> Result<Stream> {
    let r = Reader { b, what };
    r.get(0, 0x20)?;
    let codec = b[0];
    let ch = channels(flags, nodes);
    let counts = [b[1], b[2], b[3]].map(usize::from);
    if ch.iter().map(Vec::len).ne(counts) {
        return Err(invalid(format!("{what}: codec {codec} stream counts {counts:?} differ from its flags")));
    }
    let hdr = |h: usize| r.u32(h).map(|v| v as usize);
    let width = match codec {
        1 | 2 | 3 | 8 => 0,
        4 | 6 => 1,
        5 | 7 => 2,
        c => return Err(Error::Unsupported(format!("{what}: animation codec {c}"))),
    };
    let n = if codec == 1 { 1 } else { frames };
    let mut values: [Vec<Vec<[f32; 4]>>; 3] = Default::default();
    for (rank, _) in ch[0].iter().enumerate() {
        let mut out = Vec::with_capacity(n);
        for f in 0..n {
            out.push(match codec {
                1 => normalize(r.q(0x20 + 8 * rank)?, what)?,
                2 | 8 => normalize(r.f32s::<4>(0x20 + rank * hdr(0x14)? + f * 16)?, what)?,
                3 => normalize(r.q(0x20 + rank * hdr(0x14)? + f * 8)?, what)?,
                _ => {
                    let (k, t_lo, t_hi) = key(&r, 0x30, hdr(0x14)?, width, rank, f)?;
                    let at = hdr(0x20)? + k * 8;
                    let q0 = r.q(at)?;
                    match t_hi {
                        None => normalize(q0, what)?,
                        Some(th) => {
                            let q1 = r.q(at + 8)?;
                            let (wa, wb) = ((th - f) as f32, (f - t_lo) as f32);
                            normalize(std::array::from_fn(|c| q0[c] * wa + q1[c] * wb), what)?
                        }
                    }
                }
            });
        }
        values[0].push(out);
    }
    // Translations (3 floats) and scales (1 float): header offsets, strides
    // or key times, and keyframe values, per kind.
    for (k, len, offset, stride, values_at) in [(1usize, 3usize, 0xc, 0x18, 0x24), (2, 1, 0x10, 0x1c, 0x28)] {
        for (rank, _) in ch[k].iter().enumerate() {
            let mut out = Vec::with_capacity(n);
            for f in 0..n {
                let read = |at: usize| -> Result<[f32; 4]> {
                    let mut v = [0.0; 4];
                    for (c, x) in v.iter_mut().take(len).enumerate() {
                        *x = r.f32s::<1>(at + 4 * c)?[0];
                    }
                    Ok(v)
                };
                out.push(match codec {
                    1 => read(hdr(offset)? + 4 * len * rank)?,
                    2 | 3 | 8 => read(hdr(offset)? + rank * hdr(stride)? + f * 4 * len)?,
                    _ => {
                        let (key_at, t_lo, t_hi) = key(&r, hdr(offset)?, hdr(stride)?, width, rank, f)?;
                        let at = hdr(values_at)? + key_at * 4 * len;
                        let v0 = read(at)?;
                        match t_hi {
                            None => v0,
                            Some(th) => {
                                let v1 = read(at + 4 * len)?;
                                let t = (f - t_lo) as f32 / (th - t_lo) as f32;
                                std::array::from_fn(|c| v0[c] + (v1[c] - v0[c]) * t)
                            }
                        }
                    }
                });
            }
            values[k].push(out);
        }
    }
    Ok(Stream { codec, channels: ch, values })
}

/// One animation's Halo 2 blob: `(blob, static size, animated size)`,
/// movement last.
pub fn encode(clip: &Clip, screen: bool, what: &str) -> Result<(Vec<u8>, usize, usize)> {
    // A header's channel counts are bytes and its flag arrays hold `nodes`
    // bits: a stream past either would promise data the blob does not hold.
    for s in [&clip.static_stream, &clip.animated_stream].into_iter().flatten() {
        for ch in &s.channels {
            if ch.len() > usize::from(u8::MAX) || ch.iter().any(|&n| n >= clip.nodes) {
                return Err(invalid(format!("{what}: a stream drives {} channels over {} nodes", ch.len(), clip.nodes)));
            }
        }
    }
    let sample = |s: &Stream, node: usize, kind: Kind, frame: usize| {
        s.value(node, kind, frame).expect("a selected channel has a value")
    };
    let mut static_part = match &clip.static_stream {
        Some(s) => static_stream_selected(&s.channels, |n, k| sample(s, n, k, 0)),
        None => Vec::new(),
    };
    if screen && !static_part.is_empty() {
        static_part.resize(static_part.len().next_multiple_of(STREAM_ALIGN), 0);
    }
    if static_part.len() >= 0x8000 {
        return Err(Error::Unsupported(format!("{what}: static stream of {} bytes", static_part.len())));
    }
    let animated_part = match &clip.animated_stream {
        Some(s) => animated_stream_selected(clip.frames, &s.channels, screen, |n, k, f| sample(s, n, k, f)),
        None => Vec::new(),
    };
    let none = SelectedChannels::default();
    let mut blob = static_part.clone();
    blob.extend(&animated_part);
    blob.extend(flag_set_selected(clip.static_stream.as_ref().map_or(&none, |s| &s.channels), clip.nodes));
    blob.extend(flag_set_selected(clip.animated_stream.as_ref().map_or(&none, |s| &s.channels), clip.nodes));
    blob.extend(&clip.movement);
    Ok((blob, static_part.len(), animated_part.len()))
}

fn array(elements: Vec<Block>, stride: usize) -> Block {
    let mut out = Block::zeroed(elements.len() * stride);
    for (i, e) in elements.into_iter().enumerate() {
        assert_eq!(e.bytes.len(), stride);
        out.bytes[i * stride..(i + 1) * stride].copy_from_slice(&e.bytes);
        for mut f in e.fixups {
            f.offset += (i * stride) as u32;
            out.fixups.push(f);
        }
    }
    out
}

fn sorted(elements: Vec<Block>, stride: usize) -> Block {
    array(elements, stride).sorted_by_string_id(stride as u32)
}

fn put_block(b: &mut Block, at: u32, elements: Vec<Block>, stride: usize, by_name: bool) {
    if elements.is_empty() {
        return;
    }
    let n = elements.len() as u32;
    b.block(at, n, if by_name { sorted(elements, stride) } else { array(elements, stride) });
}

fn name(b: &mut Block, at: u32, s: &str) {
    if !s.is_empty() {
        b.string_id(at, s);
    }
}

fn action_blocks(list: &[Action]) -> Vec<Block> {
    list.iter()
        .map(|a| {
            let mut b = Block::zeroed(ACTION_LEN);
            name(&mut b, 0, &a.label);
            b.put_u16(4, a.graph as u16).put_u16(6, a.animation as u16);
            b
        })
        .collect()
}

fn suspension_blocks(list: &[Suspension]) -> Vec<Block> {
    list.iter()
        .map(|x| {
            let mut b = Block::zeroed(SUSPENSION_LEN);
            name(&mut b, 0, &x.label);
            b.put_u16(4, x.graph as u16).put_u16(6, x.animation as u16);
            name(&mut b, 8, &x.marker);
            b.put_f32(0xc, x.mass_point_offset).put_f32(0x10, x.full_extension).put_f32(0x14, x.full_compression);
            name(&mut b, 0x18, &x.region);
            b.put_f32(0x1c, x.destroyed_offset).put_f32(0x20, x.destroyed_extension).put_f32(0x24, x.destroyed_compression);
            b
        })
        .collect()
}

fn overlay_blocks(list: &[ObjectOverlay]) -> Vec<Block> {
    list.iter()
        .map(|x| {
            let mut b = Block::zeroed(OBJECT_OVERLAY_LEN);
            name(&mut b, 0, &x.label);
            b.put_u16(4, x.graph as u16).put_u16(6, x.animation as u16).put_u16(8, x.unknown_8 as u16).put_u16(0xa, x.controls);
            name(&mut b, 0xc, &x.function);
            b.put_u32(0x10, x.unknown_10);
            b
        })
        .collect()
}

fn ik_blocks(list: &[(String, String)]) -> Vec<Block> {
    list.iter()
        .map(|(m, a)| {
            let mut b = Block::zeroed(8);
            name(&mut b, 0, m);
            name(&mut b, 4, a);
            b
        })
        .collect()
}

/// Most bytes [`convert`] packs into one of a graph's resources: retail's
/// packing (V: the elite graph's 101 resources, the largest `0x7ff0`;
/// masterchief's 64, the largest `0x9cd8`, one animation on its own). An
/// animation larger than this has a resource of its own.
pub const RESOURCE_TARGET: usize = 0x8000;

/// The most bytes one animation's blob may hold. The guest loads a whole
/// resource into its animation cache to play any animation in it (`0x1237e0`),
/// and a blob over [`RESOURCE_TARGET`] has a resource of its own. The cache
/// fits itself to the loaded map's largest resource: retail's store (4 MiB
/// in memory mode 1, 3 MiB in modes 2 to 5) plus the resource, carved from
/// the map's arena depth (docs/engine/sim-anim/animation-cache.md,
/// `fit_to_map`). No guest index caps the size: the cache's handles index
/// `0x200` entries, not pages or bytes, a record's offset and a resource's
/// size are `u32`, and the allocator's page count is an `i32`. What bounds
/// a resource is the arena: the arena less retail's larger mode store.
/// A blob over this can never load and is refused.
pub const ANIMATION_BLOB_MAX: usize = (map::arena::TAGS.end - map::arena::TAGS.start) as usize - 0x40_0000;

/// Refuses an animation whose blob of `len` bytes no animation cache can
/// hold, naming the animation and [`ANIMATION_BLOB_MAX`].
pub(crate) fn check_blob(len: usize, what: &str) -> Result<()> {
    if len > ANIMATION_BLOB_MAX {
        return Err(Error::Unsupported(format!(
            "{what}: {len} bytes of keys, more than the animation cache can hold ({ANIMATION_BLOB_MAX:#x}, the map arena less the largest mode store)"
        )));
    }
    Ok(())
}

/// The graph's animations packed into resources of at most
/// [`RESOURCE_TARGET`] bytes, in order: each animation's resource index
/// and offset, and the resources. Every blob starts [`STREAM_ALIGN`]ed.
fn pack(blobs: &[Vec<u8>]) -> (Vec<(u32, u32)>, Vec<Vec<u8>>) {
    let mut at = Vec::with_capacity(blobs.len());
    let mut resources: Vec<Vec<u8>> = Vec::new();
    for blob in blobs {
        let start = resources.last().map_or(0, |r| r.len().next_multiple_of(STREAM_ALIGN));
        if resources.is_empty() || (start > 0 && start + blob.len() > RESOURCE_TARGET) {
            resources.push(Vec::new());
        }
        let index = resources.len() as u32 - 1;
        let r = resources.last_mut().expect("pushed");
        r.resize(r.len().next_multiple_of(STREAM_ALIGN), 0);
        at.push((index, r.len() as u32));
        r.extend_from_slice(blob);
    }
    (at, resources)
}

/// The graph as a Halo 2 `jmad` root and its raw resources ([`SELF_ID`]
/// stands for the tag, [`RawRef::Local`] `k` for resource `k`), packed as
/// retail packs them ([`RESOURCE_TARGET`]) so the guest's animation cache
/// loads only the resources an animation needs.
pub fn convert(g: &Graph) -> Result<(Block, Vec<(Vec<u8>, u32)>)> {
    convert_with(g, &[])
}

/// [`convert`] with the Halo 2 stand-in datum of each of the graph's sound
/// references (`sounds[i]` for `g.sounds[i]`; `None`, or past the end: the
/// sound is not stored). The graph keeps the references that have one and
/// each animation's events that play them.
pub fn convert_with(g: &Graph, sounds: &[Option<map::TagId>]) -> Result<(Block, Vec<(Vec<u8>, u32)>)> {
    // The graph's reference index -> the written one.
    let mut sound_at: Vec<Option<i16>> = Vec::new();
    let mut refs = Vec::new();
    for (i, x) in g.sounds.iter().enumerate() {
        match sounds.get(i).copied().flatten() {
            Some(id) if refs.len() < i16::MAX as usize => {
                sound_at.push(Some(refs.len() as i16));
                let mut b = Block::zeroed(SOUND_REF_LEN);
                b.tag_ref(0, id).put_u16(8, x.flags);
                refs.push(b);
            }
            _ => sound_at.push(None),
        }
    }
    let nodes = g.nodes.len();
    let a = flag_array_bytes(nodes);
    let mut blobs = Vec::with_capacity(g.animations.len());
    let mut sizes = Vec::with_capacity(g.animations.len());
    for anim in &g.animations {
        let what = format!("{}: {}", g.path, anim.name);
        let (blob, static_size, animated_size) = encode(&anim.clip, anim.screen.is_some(), &what)?;
        check_blob(blob.len(), &what)?;
        blobs.push(blob);
        sizes.push((static_size, animated_size));
    }
    let (placed, resources) = pack(&blobs);
    let mut records = Vec::new();
    for ((anim, &(static_size, animated_size)), &(index, offset)) in g.animations.iter().zip(&sizes).zip(&placed) {
        let what = format!("{}: {}", g.path, anim.name);
        let movement = i16::try_from(anim.clip.movement.len())
            .map_err(|_| Error::Unsupported(format!("{what}: root movement exceeds i16")))?;
        let mut r = Block::zeroed(ANIMATION_LEN);
        name(&mut r, 0, &anim.name);
        r.put_u32(4, anim.node_list_checksum);
        r.bytes[0x10] = anim.kind;
        r.bytes[0x11] = anim.frame_info;
        r.bytes[0x12] = anim.screen.unwrap_or(0xff);
        r.bytes[0x13] = nodes as u8;
        r.put_u16(0x14, anim.clip.frames as u16)
            .put_u16(0x16, IN_RESOURCE)
            .put_u16(0x18, anim.playback)
            .put_f32(0x1c, anim.weight)
            .put_u32(0x24, index)
            .put_u32(0x28, offset)
            .put_u16(0x2c, u16::MAX)
            .put_u16(0x2e, anim.loop_frame.clamp(0, anim.clip.frames as i16 - 1) as u16)
            .put_u16(0x30, anim.parent as u16)
            .put_u16(0x32, anim.next as u16);
        r.bytes[0x3c] = (3 * a) as u8;
        r.bytes[0x3d] = (3 * a) as u8;
        r.put_u16(0x3e, movement as u16)
            .put_u16(0x42, static_size as u16)
            .put_u32(0x48, animated_size as u32);
        let events = anim
            .frame_events
            .iter()
            .map(|&(t, f)| {
                let mut e = Block::zeroed(4);
                e.put_u16(0, t as u16).put_u16(2, f as u16);
                e
            })
            .collect();
        put_block(&mut r, 0x4c, events, 4, false);
        let heard = anim
            .sound_events
            .iter()
            .filter_map(|e| {
                let at = sound_at.get(e.index as usize).copied().flatten()?;
                let mut b = Block::zeroed(SOUND_EVENT_LEN);
                b.put_u16(0, at as u16).put_u16(2, e.frame as u16);
                name(&mut b, 4, &e.marker);
                Some(b)
            })
            .collect();
        put_block(&mut r, 0x54, heard, SOUND_EVENT_LEN, false);
        records.push(r);
    }

    let node_blocks = g
        .nodes
        .iter()
        .map(|n| {
            let mut b = Block::zeroed(NODE_LEN);
            name(&mut b, 0, &n.name);
            b.put_u16(4, n.next_sibling as u16)
                .put_u16(6, n.first_child as u16)
                .put_u16(8, n.parent as u16)
                .put_u16(0xa, u16::from(n.model_flags))
                .put_u32(0xc, u32::from(n.joint_flags))
                .put_f32(0x10, n.base_vector[0])
                .put_f32(0x14, n.base_vector[1])
                .put_f32(0x18, n.base_vector[2])
                .put_f32(0x1c, n.vector_range);
            b
        })
        .collect();
    let screens = g
        .screens
        .iter()
        .map(|s| {
            let mut b = Block::zeroed(SCREEN_LEN);
            name(&mut b, 0, &s.label);
            b.put_f32(4, s.yaw[0])
                .put_f32(8, s.yaw[1])
                .put_u16(0xc, s.yaw_frames[0] as u16)
                .put_u16(0xe, s.yaw_frames[1] as u16)
                .put_f32(0x10, s.pitch[0])
                .put_f32(0x14, s.pitch[1])
                .put_u16(0x18, s.pitch_frames[0] as u16)
                .put_u16(0x1a, s.pitch_frames[1] as u16);
            b
        })
        .collect();
    let modes = g
        .modes
        .iter()
        .map(|md| {
            let classes = md
                .classes
                .iter()
                .map(|c| {
                    let types = c.types.iter().map(weapon_type).collect();
                    let mut b = Block::zeroed(CLASS_LEN);
                    name(&mut b, 0, &c.label);
                    put_block(&mut b, 4, types, TYPE_LEN, true);
                    put_block(&mut b, 0xc, ik_blocks(&c.ik), 8, false);
                    b
                })
                .collect();
            let mut b = Block::zeroed(MODE_LEN);
            name(&mut b, 0, &md.label);
            put_block(&mut b, 4, classes, CLASS_LEN, true);
            put_block(&mut b, 0xc, ik_blocks(&md.ik), 8, false);
            b
        })
        .collect();
    let weapons = g
        .weapons
        .iter()
        .map(|(w, c)| {
            let mut b = Block::zeroed(8);
            name(&mut b, 0, w);
            name(&mut b, 4, c);
            b
        })
        .collect();

    let entries = resources
        .iter()
        .enumerate()
        .map(|(k, bytes)| {
            let mut res = Block::zeroed(RESOURCE_LEN);
            res.tag_id(0, SELF_ID)
                .put_u32(4, bytes.len() as u32)
                .raw(8, RawRef::Local(RawId(k)))
                .put_u32(0xc, u32::MAX)
                .put_u32(0x10, 0);
            res
        })
        .collect();

    let mut h = Block::zeroed(HEADER_LEN);
    h.tag_ref(0, map::TagId::NULL);
    put_block(&mut h, 0xc, node_blocks, NODE_LEN, false);
    put_block(&mut h, 0x14, refs, SOUND_REF_LEN, false);
    put_block(&mut h, 0x24, screens, SCREEN_LEN, false);
    put_block(&mut h, 0x2c, records, ANIMATION_LEN, false);
    put_block(&mut h, 0x34, modes, MODE_LEN, true);
    put_block(&mut h, 0x3c, suspension_blocks(&g.suspension), SUSPENSION_LEN, false);
    put_block(&mut h, 0x44, overlay_blocks(&g.object_overlays), OBJECT_OVERLAY_LEN, false);
    put_block(&mut h, 0x54, weapons, 8, true);
    // Arm masks: the left arm's nodes at +0x5c, every other node at +0x7c,
    // bit n % 8 of byte n / 8.
    for n in 0..nodes {
        let at = if g.left_arm.contains(&n) { 0x5c } else { 0x7c };
        h.bytes[at + n / 8] |= 1 << (n % 8);
    }
    put_block(&mut h, 0xac, entries, RESOURCE_LEN, false);
    Ok((h, resources.into_iter().map(|r| (r, 0x200)).collect()))
}

fn weapon_type(t: &WeaponType) -> Block {
    let damage = t
        .damage
        .iter()
        .map(|d| {
            let directions = d
                .directions
                .iter()
                .map(|regions| {
                    let mut list = Block::zeroed(4 * regions.len());
                    for (i, &(graph, anim)) in regions.iter().enumerate() {
                        list.put_u16(4 * i, graph as u16).put_u16(4 * i + 2, anim as u16);
                    }
                    let mut b = Block::zeroed(8);
                    if !regions.is_empty() {
                        b.block(0, regions.len() as u32, list);
                    }
                    b
                })
                .collect();
            let mut b = Block::zeroed(DAMAGE_LEN);
            name(&mut b, 0, &d.label);
            put_block(&mut b, 4, directions, 8, false);
            b
        })
        .collect();
    let transitions = t
        .transitions
        .iter()
        .map(|x| {
            let destinations = x
                .destinations
                .iter()
                .map(|d| {
                    let mut b = Block::zeroed(DESTINATION_LEN);
                    name(&mut b, 0, &d.full_name);
                    name(&mut b, 4, &d.mode);
                    name(&mut b, 8, &d.state);
                    b.bytes[0xc..0x10].copy_from_slice(&d.link);
                    b.put_u16(0x10, d.graph as u16).put_u16(0x12, d.animation as u16);
                    b
                })
                .collect();
            let mut b = Block::zeroed(TRANSITION_LEN);
            name(&mut b, 0, &x.full_name);
            name(&mut b, 4, &x.state);
            b.put_u16(8, x.unknown_8 as u16);
            b.bytes[0xa..0xc].copy_from_slice(&x.index);
            put_block(&mut b, 0xc, destinations, DESTINATION_LEN, false);
            b
        })
        .collect();
    let mut b = Block::zeroed(TYPE_LEN);
    name(&mut b, 0, &t.label);
    put_block(&mut b, 4, action_blocks(&t.actions), ACTION_LEN, true);
    put_block(&mut b, 0xc, action_blocks(&t.overlays), ACTION_LEN, true);
    put_block(&mut b, 0x14, damage, DAMAGE_LEN, true);
    put_block(&mut b, 0x1c, transitions, TRANSITION_LEN, true);
    b
}
