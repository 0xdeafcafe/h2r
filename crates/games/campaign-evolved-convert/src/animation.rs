//! Source animation members, with compatible node channels validated by the
//! canonical animation sampler. Source-only IK and object-space streams are
//! retained as named gaps; they are never mistaken for ordinary node keys.

use std::collections::BTreeMap;

use campaign_evolved_tags::{Struct, Tag};
use tags::anim::{Animation, AnimationType, DataSizes};
use tags::anim_sample::AnimationClip;
use tags::wire::StringId;

/// A source resource member. Slices borrow the decoded tag, so a dependency
/// cache can share one decoded graph across every weapon which names it.
#[derive(Debug)]
pub struct Member<'a> {
    pub group: usize,
    pub member: usize,
    pub nodes: usize,
    pub frames: usize,
    pub movement_type: i64,
    /// The graph's source codec-pack ABI, distinct from a stream codec byte.
    pub codec_pack: i64,
    pub sizes: BTreeMap<String, usize>,
    pub data: &'a [u8],
}

/// A validated canonical node-channel blob and its limitations. The graph's
/// actions/events and source-only constraint streams still require conversion.
#[derive(Debug)]
pub struct NodeClip {
    pub frames: usize,
    pub nodes: usize,
    pub sizes: DataSizes,
    pub data: Vec<u8>,
    pub gaps: Vec<String>,
    pub sampled: AnimationClip,
}

/// A graph animation resolved to its actual resource member. Indices keep the
/// source graph's order; no host idle/reload animation is substituted.
#[derive(Debug)]
pub struct NamedClip {
    pub name: String,
    pub kind: AnimationType,
    pub group: usize,
    pub member: usize,
    pub loop_frame: usize,
    pub source_hz: u32,
    pub parent: i16,
    pub next: i16,
    pub clip: NodeClip,
}

/// Explicit authored-time conversion to the host's 30Hz animation graph.
#[derive(Clone, Copy, Debug)]
struct Timeline {
    source_frames: usize,
    source_hz: u32,
    frames: usize,
}
impl Timeline {
    fn new(source_frames: usize, source_hz: u32) -> Result<Self, String> {
        if source_frames == 0 {
            return Err("cannot resample an empty source animation".into());
        }
        let frames = match source_hz {
            30 => source_frames,
            60 => source_frames.div_ceil(2),
            _ => return Err("unsupported source animation sample rate".into()),
        };
        Ok(Self {
            source_frames,
            source_hz,
            frames,
        })
    }
    fn source_frame(self, frame: usize) -> f32 {
        if self.frames == 1 {
            return (self.source_frames - 1) as f32;
        }
        (frame as f64 * (self.source_frames - 1) as f64 / (self.frames - 1) as f64) as f32
    }
    fn marker(self, source: usize) -> usize {
        if self.source_frames == 1 {
            return 0;
        }
        (source * (self.frames - 1) + (self.source_frames - 1) / 2) / (self.source_frames - 1)
    }
}

/// A canonical graph with the source rig and clips. The caller installs its
/// raw resources and fixes SELF_ID through the ordinary shared tag writer.
pub struct ConvertedGraph {
    pub root: map::build::Block,
    pub raw: Vec<(Vec<u8>, u32)>,
    pub nodes: Vec<String>,
    pub gaps: Vec<String>,
}

/// Nodes explicitly assigned semantic roles by the source graph's typed
/// animation_usage_enumeration. No spelling/suffix inference is performed.
pub fn semantic_nodes(graph: &Tag) -> Result<Vec<String>, String> {
    let definitions = graph
        .root
        .structure("definitions")
        .ok_or("missing source graph definitions")?;
    let nodes = rows(definitions, "skeleton nodes")?;
    let mut result = Vec::new();
    for row in rows(definitions, "node usage")? {
        let usage = row
            .integer("usage")
            .ok_or("missing source graph node usage enum")?;
        if !(0..22).contains(&usage) {
            return Err(format!("unknown source graph node usage {usage}"));
        }
        let node = row
            .integer("node to use")
            .ok_or("missing source graph semantic node index")?;
        if node == -1 {
            continue;
        }
        let row = usize::try_from(node)
            .ok()
            .and_then(|i| nodes.get(i))
            .ok_or("source graph semantic node index exceeds rig")?;
        let name = text(row, "name")?;
        if !result.contains(&name) {
            result.push(name);
        }
    }
    Ok(result)
}

fn text(row: &Struct, field: &str) -> Result<String, String> {
    row.string_id_text(field)
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .map(str::to_owned)
        .ok_or_else(|| format!("missing or invalid animation {field}"))
}

fn rows<'a>(row: &'a Struct, field: &str) -> Result<&'a [Struct], String> {
    row.block(field)
        .ok_or_else(|| format!("missing animation block {field}"))
}

fn optional_label(row: &Struct) -> Result<String, String> {
    row.string_id_text("label")
        .filter(|s| !s.contains('\0'))
        .map(str::to_owned)
        .ok_or("missing or invalid source animation label".into())
}

/// Write source clips and action routes against an explicitly matching rig.
/// This neither retargets a graph to a donor body nor guesses a node order.
pub fn write(graph: &Tag, path: &str, rig: &[String]) -> Result<ConvertedGraph, String> {
    write_with_events(graph, path, rig, None)
}

/// As [`write`], applying the referenced source `frms` event list. The
/// dependency loader supplies that exact tag; no event-list path is guessed.
pub fn write_with_events(
    graph: &Tag,
    path: &str,
    rig: &[String],
    events: Option<&Tag>,
) -> Result<ConvertedGraph, String> {
    use h3_convert::animation as out;
    use tags::anim_keys::Kind;
    let definitions = graph
        .root
        .structure("definitions")
        .ok_or("missing graph definitions")?;
    if definitions
        .reference("parent animation graph")
        .is_some_and(|r| !r.path.is_empty())
    {
        return Err("source graph inheritance requires dependency flattening".into());
    }
    let source_nodes = rows(definitions, "skeleton nodes")?;
    if source_nodes.is_empty() || source_nodes.len() > 255 {
        return Err("unsupported source graph node count".into());
    }
    let mut converted = out::Graph {
        path: path.into(),
        ..Default::default()
    };
    let mut timelines = BTreeMap::<String, Timeline>::new();
    let mut names = Vec::new();
    let mut unique = std::collections::BTreeSet::new();
    let node_index = |row: &Struct, field: &str| -> Result<i16, String> {
        row.integer(field)
            .and_then(|n| i16::try_from(n).ok())
            .filter(|&n| n >= -1 && (n < 0 || (n as usize) < source_nodes.len()))
            .ok_or_else(|| format!("invalid graph node {field}"))
    };
    for row in source_nodes {
        let name = text(row, "name")?;
        if !unique.insert(name.clone()) {
            return Err(format!("duplicate source rig node {name}"));
        }
        names.push(name.clone());
        let flags = row
            .flags("model flags")
            .ok_or("missing graph model flags")?;
        if flags & !0x3f != 0 {
            converted.losses.push(format!(
                "node {name}: source model flags {:#x} beyond the canonical mask",
                flags & !0x3f
            ));
        }
        let base_vector = row
            .point3("base vector")
            .ok_or("missing graph base vector")?;
        let vector_range = row
            .real("vector range")
            .ok_or("missing graph vector range")?;
        if !base_vector
            .into_iter()
            .chain([vector_range])
            .all(f32::is_finite)
        {
            return Err("nonfinite graph node data".into());
        }
        converted.nodes.push(out::GraphNode {
            name,
            next_sibling: node_index(row, "next sibling node index")?,
            first_child: node_index(row, "first child node index")?,
            parent: node_index(row, "parent node index")?,
            model_flags: (flags & 0x3f) as u8,
            joint_flags: 0,
            base_vector,
            vector_range,
        });
    }
    for start in 0..converted.nodes.len() {
        let mut current = start as i16;
        let mut seen = std::collections::BTreeSet::new();
        while current >= 0 {
            if !seen.insert(current) {
                return Err("source graph parent cycle".into());
            }
            current = converted.nodes[current as usize].parent;
        }
    }
    let named = clips(graph)?;
    let source_animations = rows(definitions, "animations")?;
    for (source, named) in source_animations.iter().zip(named) {
        if named.clip.nodes != names.len() {
            return Err(format!(
                "{}: clip and graph rig node counts differ",
                named.name
            ));
        }
        let timeline = Timeline::new(named.clip.frames, named.source_hz)?;
        if timeline.source_hz != 30 {
            converted.losses.push(format!("{}: 60Hz source resampled from {} to {} canonical 30Hz frames; nominal duration and loop/event timing quantization are at most 1/60s",named.name,timeline.source_frames,timeline.frames));
            if timeline.frames == 1 && timeline.source_frames > 1 {
                converted.losses.push(format!("{}: two source endpoint poses collapse to the final pose in one canonical frame",named.name));
            }
        }
        timelines.insert(named.name.clone(), timeline);
        let poses = (0..timeline.frames)
            .map(|f| {
                named
                    .clip
                    .sampled
                    .sample(timeline.source_frame(f))
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let flags_at =
            usize::from(named.clip.sizes.static_size) + named.clip.sizes.animated_size as usize;
        let flag_array = tags::anim_sample::flag_array_bytes(names.len());
        let stream = |animated: bool| -> Result<Option<out::Stream>, String> {
            let size = if animated {
                named.clip.sizes.animated_size as usize
            } else {
                usize::from(named.clip.sizes.static_size)
            };
            if size == 0 {
                return Ok(None);
            }
            let at = flags_at
                + if animated {
                    usize::from(named.clip.sizes.static_flags)
                } else {
                    0
                };
            let flags = named
                .clip
                .data
                .get(at..at + 3 * flag_array)
                .ok_or("source flag set is truncated")?;
            let channels: tags::anim_write::SelectedChannels = std::array::from_fn(|kind| {
                (0..names.len())
                    .filter(|&n| flags[kind * flag_array + n / 8] & (1 << (n % 8)) != 0)
                    .collect()
            });
            let mut values: [Vec<Vec<[f32; 4]>>; 3] = Default::default();
            for (k, kind) in [Kind::Rotation, Kind::Translation, Kind::Scale]
                .into_iter()
                .enumerate()
            {
                for &node in &channels[k] {
                    let frames = if animated { poses.len() } else { 1 };
                    values[k].push(
                        (0..frames)
                            .map(|frame| {
                                let node = poses[frame].nodes[node];
                                match kind {
                                    Kind::Rotation => node.rotation,
                                    Kind::Translation => [
                                        node.translation[0],
                                        node.translation[1],
                                        node.translation[2],
                                        0.,
                                    ],
                                    Kind::Scale => [node.scale, 0., 0., 0.],
                                }
                            })
                            .collect(),
                    );
                }
            }
            Ok(Some(out::Stream {
                codec: if animated { 3 } else { 1 },
                channels,
                values,
            }))
        };
        let weight = source.real("weight").ok_or("missing animation weight")?;
        if !weight.is_finite() {
            return Err("nonfinite source animation weight".into());
        }
        let playback = source
            .flags("user flags")
            .ok_or("missing source animation user flags")?;
        if playback != 0 {
            converted.losses.push(format!(
                "{}: source user flags {playback:#x} are not canonical playback flags",
                named.name
            ));
        }
        converted.losses.extend(
            named
                .clip
                .gaps
                .iter()
                .filter(|gap| !gap.starts_with("frame events:"))
                .map(|gap| format!("{}: {gap}", named.name)),
        );
        let shared = rows(source, "shared animation data")?;
        let [shared] = shared else {
            return Err("animation has multiple shared data records".into());
        };
        let mut frame_events = Vec::new();
        for event in shared.block("frame events").unwrap_or_default() {
            if let Some(event) =
                frame_event(event, named.clip.frames, &named.name, &mut converted.losses)?
            {
                frame_events.push(event);
            }
        }
        converted.animations.push(out::Animation {
            name: named.name,
            weight,
            loop_frame: timeline.marker(named.loop_frame) as i16,
            playback: 0,
            screen: None,
            kind: named.kind.as_u8(),
            frame_info: 0,
            node_list_checksum: 0,
            parent: named.parent,
            next: named.next,
            frame_events,
            sound_events: Vec::new(),
            clip: out::Clip {
                frames: timeline.frames,
                nodes: named.clip.nodes,
                static_stream: stream(false)?,
                animated_stream: stream(true)?,
                movement: Vec::new(),
            },
        });
    }
    let imported = definitions
        .reference("imported events")
        .filter(|r| !r.path.is_empty());
    match (imported,events) {
        (Some(reference),None)=>converted.losses.push(format!("source imported event list {} is not supplied; reload/fire keyframe timing is unverified",reference.path)),
        (Some(reference),Some(events))=>{
            if reference.group!="frms" || events.group!="frms" {return Err("source imported event list must be frms".into());}
            for row in rows(&events.root,"frame events")? {
                let mut name=row.string_id_text("animation name").filter(|n|!n.contains('\0')).ok_or("invalid imported animation name encoding")?.to_owned();
                if name.is_empty() {
                    let declared=rows(row,"animation events")?.iter().filter_map(|event|event.string_id_text("animation name")).filter(|n|!n.is_empty()).collect::<std::collections::BTreeSet<_>>();
                    if declared.len()==1 {
                        name=(*declared.first().unwrap()).to_owned();
                    } else if declared.is_empty() {
                        // clips() has validated that every graph clip has a
                        // nonempty name. This frms row has no animation key
                        // either on the container or on its events, so the
                        // graph's name lookup cannot reach it. No clip/index
                        // is deleted or renumbered to accommodate the row.
                        converted.losses.push("unreachable imported event record with no outer or inner animation name; graph has no unnamed clips".into());
                        continue;
                    } else {return Err("unnamed imported event container declares multiple animation identities".into());}
                }
                let animation=converted.animations.iter_mut().find(|a|a.name==name).ok_or_else(||format!("event list names absent animation {name}"))?;
                let timeline=timelines[&name];
                if count(row,"animation frame count")? != timeline.source_frames {return Err(format!("{name}: event list and clip frame counts differ"));}
                for event in rows(row,"animation events")? {
                    if let Some(event_name)=event.string_id_text("animation name") && !event_name.is_empty() && event_name!=name {return Err(format!("{name}: imported event names another animation {event_name}"));}
                    if let Some(event)=frame_event(event,timeline.source_frames,&name,&mut converted.losses)? {animation.frame_events.push(event);}
                }
                for field in ["sound events","effect events","dialogue events"] {
                    if let Some(events)=row.block(field) && !events.is_empty() {converted.losses.push(format!("{name}: imported {field}: {} source events require dependency conversion",events.len()));}
                }
            }
        },
        (None,Some(_))=>return Err("an event list was supplied to a graph with no imported-events reference".into()),
        (None,None)=>{},
    }
    for animation in &mut converted.animations {
        let timeline = timelines[&animation.name];
        for (_, frame) in &mut animation.frame_events {
            *frame = timeline.marker(*frame as usize) as i16;
        }
        animation
            .frame_events
            .sort_unstable_by_key(|&(kind, frame)| (frame, kind));
        animation.frame_events.dedup();
    }
    let content = graph
        .root
        .structure("content")
        .ok_or("missing animation content")?;
    let runtime = graph.root.structure("run time data");
    let inherits = ["inheritence list", "new inheritance list"]
        .into_iter()
        .map(|name| {
            runtime
                .and_then(|r| r.block(name))
                .map_or(0, <[Struct]>::len)
        })
        .max()
        .unwrap_or(0);
    let reference = |row: &Struct| action_reference(row, converted.animations.len(), inherits);
    let actions = |set: &Struct, field: &str| -> Result<Vec<out::Action>, String> {
        rows(set, field)?
            .iter()
            .map(|row| {
                let (graph, animation) = reference(row)?;
                Ok(out::Action {
                    label: text(row, "label")?,
                    graph,
                    animation,
                })
            })
            .collect()
    };
    for mode in rows(content, "modes")? {
        let mode_name = text(mode, "label")?;
        let mut classes = Vec::new();
        for class in rows(mode, "weapon class")? {
            let mut types = Vec::new();
            for weapon in rows(class, "weapon type")? {
                let [set] = rows(weapon, "sets")? else {
                    return Err("source weapon type has multiple animation sets; explicit set selection is required".into());
                };
                let label = optional_label(weapon)?;
                let damage = rows(set, "death and damage")?
                    .iter()
                    .map(|damage| {
                        let directions = rows(damage, "directions")?
                            .iter()
                            .map(|direction| {
                                rows(direction, "regions")?.iter().map(&reference).collect()
                            })
                            .collect::<Result<Vec<Vec<_>>, String>>()?;
                        Ok(out::Damage {
                            label: text(damage, "label")?,
                            directions,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let transitions = rows(set, "transitions")?
                    .iter()
                    .map(|transition| {
                        let state = text(transition, "state name")?;
                        let destinations = rows(transition, "destinations")?
                            .iter()
                            .map(|destination| {
                                let destination_mode = destination
                                    .string_id_text("mode name")
                                    .filter(|n| !n.contains('\0'))
                                    .ok_or("invalid transition mode name")?
                                    .to_owned();
                                let destination_state = text(destination, "state name")?;
                                let (graph, animation) = reference(destination)?;
                                Ok(out::Destination {
                                    full_name: qualified_state(
                                        &destination_mode,
                                        &destination_state,
                                    ),
                                    mode: destination_mode,
                                    state: destination_state,
                                    link: [0, 0, u8::MAX, u8::MAX],
                                    graph,
                                    animation,
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        // The source state is one opaque identity, without the
                        // host's keyframe-link or two numeric substate indices.
                        // Preserve that identity and use the explicit unindexed,
                        // no-keyframe canonical route rather than casting a SID.
                        Ok(out::Transition {
                            full_name: qualified_state(&mode_name, &state),
                            state,
                            unknown_8: 0,
                            index: [u8::MAX; 2],
                            destinations,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                types.push(out::WeaponType {
                    label,
                    actions: actions(set, "actions")?,
                    overlays: actions(set, "overlay animations")?,
                    damage,
                    transitions,
                });
            }
            classes.push(out::WeaponClass {
                label: optional_label(class)?,
                types,
                ik: Vec::new(),
            });
        }
        converted.modes.push(out::Mode {
            label: mode_name,
            classes,
            ik: Vec::new(),
        });
    }
    for field in [
        "NEW blend screens",
        "NEW function overlays",
        "overlay groups",
        "ik data",
        "ik sets",
        "ik chains",
        "gaits",
        "gait groups",
    ] {
        if let Some(rows) = definitions.block(field)
            && !rows.is_empty()
        {
            converted.losses.push(format!(
                "{field}: {} source entries require constraint/overlay routing",
                rows.len()
            ));
        }
    }
    // Source arm masks are kept only when present and within the source rig.
    if let Some(runtime) = graph.root.structure("run time data")
        && let Some(mask) = runtime.array("left arm bit vector")
    {
        for (word, row) in mask.iter().enumerate() {
            let bits = row.integer("flag data").ok_or("missing source arm flags")? as u32;
            for bit in 0..32 {
                let n = word * 32 + bit;
                if bits & (1 << bit) != 0 {
                    if n >= names.len() {
                        return Err("source arm mask exceeds rig".into());
                    }
                    converted.left_arm.push(n);
                }
            }
        }
    }
    if names != rig {
        compact_graph(&mut converted, rig)?;
        names = converted.nodes.iter().map(|n| n.name.clone()).collect();
    }
    let (root, raw) = out::convert(&converted).map_err(|e| e.to_string())?;
    Ok(ConvertedGraph {
        root,
        raw,
        nodes: names,
        gaps: converted.losses,
    })
}

fn compact_graph(graph: &mut h3_convert::animation::Graph, rig: &[String]) -> Result<(), String> {
    let names = graph
        .nodes
        .iter()
        .map(|n| n.name.clone())
        .collect::<Vec<_>>();
    let parents = graph.nodes.iter().map(|n| n.parent).collect::<Vec<_>>();
    let map = crate::rig_compact::index_map(
        &names,
        &parents,
        rig,
        tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT,
    )?;
    let retained = names
        .iter()
        .enumerate()
        .filter(|(i, _)| map[*i].is_some())
        .map(|(_, n)| n.clone())
        .collect::<Vec<_>>();
    if retained != rig {
        return Err("compact graph rig must retain exact source order and all ancestors".into());
    }
    let mut nodes = graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| map[*i].is_some())
        .map(|(_, n)| n.clone())
        .collect::<Vec<_>>();
    for node in &mut nodes {
        node.parent = if node.parent < 0 {
            -1
        } else {
            map[node.parent as usize].ok_or("compact graph parent removed")? as i16
        };
        node.next_sibling = -1;
        node.first_child = -1;
    }
    for index in (0..nodes.len()).rev() {
        let parent = nodes[index].parent;
        if parent >= 0 {
            nodes[index].next_sibling = nodes[parent as usize].first_child;
            nodes[parent as usize].first_child = index as i16;
        }
    }
    for animation in &mut graph.animations {
        compact_clip(&mut animation.clip, &map, nodes.len());
    }
    graph.left_arm = graph.left_arm.iter().filter_map(|&i| map[i]).collect();
    graph.losses.push(format!("lossless first-person graph compaction: {} source nodes to {}; removed only nodes outside geometry/marker/ancestor closure; retained local channels and all animation routes unchanged",names.len(),nodes.len()));
    graph.nodes = nodes;
    Ok(())
}

fn compact_clip(clip: &mut h3_convert::animation::Clip, map: &[Option<usize>], nodes: usize) {
    clip.nodes = nodes;
    for stream in [&mut clip.static_stream, &mut clip.animated_stream]
        .into_iter()
        .flatten()
    {
        for kind in 0..3 {
            let mut channels = Vec::new();
            let mut values = Vec::new();
            for (&old, value) in stream.channels[kind].iter().zip(&stream.values[kind]) {
                if let Some(new) = map[old] {
                    channels.push(new);
                    values.push(value.clone());
                }
            }
            stream.channels[kind] = channels;
            stream.values[kind] = values;
        }
    }
}

/// A canonical transition key is its mode and state; the state remains the
/// exact source string, without manufacturing numeric substate indices.
fn qualified_state(mode: &str, state: &str) -> String {
    if mode.is_empty() {
        state.to_owned()
    } else {
        format!("{mode}:{state}")
    }
}

fn action_reference(
    row: &Struct,
    animations: usize,
    inherits: usize,
) -> Result<(i16, i16), String> {
    let reference = row
        .structure("animation")
        .ok_or("missing action animation reference")?;
    let graph = reference
        .integer("graph index")
        .and_then(|n| i16::try_from(n).ok())
        .filter(|&n| n >= -1)
        .ok_or("invalid action graph index")?;
    let animation = reference
        .integer("animation")
        .and_then(|n| i16::try_from(n).ok())
        .filter(|&n| n >= -1)
        .ok_or("invalid action animation index")?;
    // A named but explicitly unassigned action stays in the mode tree with
    // its null animation. Do not delete it or substitute any donor clip.
    if animation == -1 {
        return Ok((-1, -1));
    }
    if animation as usize >= animations {
        return Err(format!(
            "action animation {animation} is outside {animations} source clips"
        ));
    }
    // Graph 0 is self only in the absence of an inheritance list. Reuse the
    // established H3/host convention, rather than treating every 0 as self.
    h3_convert::animation::own_ref(graph,animation,inherits).ok_or_else(||format!("action graph {graph} selects an external graph among {inherits} inherited entries; dependency flattening is required"))
}

/// Translate the documented source event vocabulary into the host vocabulary.
/// In particular source 0 is `none`, not the host's primary keyframe.
fn frame_event(
    row: &Struct,
    frames: usize,
    animation: &str,
    gaps: &mut Vec<String>,
) -> Result<Option<(i16, i16)>, String> {
    let field = row
        .field("type")
        .ok_or("source frame event type is missing")?;
    if field.definition != "frame_event_type_new" {
        return Err(format!(
            "{animation}: source frame event enum is not frame_event_type_new"
        ));
    }
    let source = row
        .integer("type")
        .ok_or("source frame event type is not an integer")?;
    let target = match source {
        0 => return Ok(None),
        1 => 0,  // primary keyframe
        2 => 1,  // secondary keyframe
        4 => 2,  // left foot
        5 => 3,  // right foot
        6 => 4,  // allow interruption
        8 => 9,  // both-feet shuffle
        9 => 10, // body impact
        n if n >= 0 => {
            gaps.push(format!(
                "{animation}: source frame event type {n} has no verified canonical meaning"
            ));
            return Ok(None);
        }
        _ => return Err(format!("{animation}: negative source frame event type")),
    };
    let frame = row
        .integer("frame")
        .ok_or("source frame event has no frame")?;
    let offset = row.integer("frame offset").unwrap_or(0);
    let frame = frame
        .checked_add(offset)
        .ok_or("source frame event offset overflow")?;
    if frame < 0 || frame >= frames as i64 || frame > i16::MAX as i64 {
        return Err(format!(
            "{animation}: source frame event {frame} is outside {frames} frames"
        ));
    }
    Ok(Some((target, frame as i16)))
}

/// Resolve graph animation records to named, validated source channel data.
/// Shared references to another graph require the caller's dependency cache;
/// this entry point refuses them rather than substituting a local member.
pub fn clips(graph: &Tag) -> Result<Vec<NamedClip>, String> {
    let members = members(graph)?;
    let definitions = graph
        .root
        .structure("definitions")
        .ok_or("missing animation graph definitions")?;
    let animations = definitions
        .block("animations")
        .ok_or("missing graph animations")?;
    let mut result = Vec::with_capacity(animations.len());
    let mut names = std::collections::BTreeSet::new();
    for animation in animations {
        let name = animation
            .string_id_text("name")
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .ok_or("animation name is absent or not valid text")?
            .to_owned();
        if !names.insert(name.clone()) {
            return Err(format!("duplicate source animation {name}"));
        }
        if let Some(reference) = animation
            .structure("shared animation reference")
            .and_then(|r| r.reference("graph reference"))
            && !reference.path.is_empty()
        {
            return Err(format!(
                "animation {name} requires external shared graph {}",
                reference.path
            ));
        }
        let rows = animation
            .block("shared animation data")
            .ok_or("missing shared animation data")?;
        let [shared] = rows else {
            return Err(format!(
                "animation {name}: requires exactly one shared data record"
            ));
        };
        // The source enum is 0=30Hz, 1=60Hz. Canonical graph frames run at
        // 30Hz; copying a 60Hz clip changes its duration and marker timing.
        let source_hz = match shared.integer("authored frame rate") {
            None | Some(0) => 30,
            Some(1) => 60,
            Some(rate) => {
                return Err(format!(
                    "animation {name}: unknown authored frame-rate enum {rate}"
                ));
            }
        };
        let group = count(shared, "resource_group")?;
        let member = count(shared, "resource_group_member")?;
        let source = members
            .iter()
            .find(|m| m.group == group && m.member == member)
            .ok_or_else(|| {
                format!("animation {name}: resource member {group}/{member} is absent")
            })?;
        if count(shared, "node count")? != source.nodes
            || count(shared, "frame count")? != source.frames
        {
            return Err(format!(
                "animation {name}: graph and resource dimensions disagree"
            ));
        }
        let kind = match shared.integer("animation type") {
            Some(1) => AnimationType::Base,
            Some(2) => AnimationType::Overlay,
            Some(3) => AnimationType::Replacement,
            _ => return Err(format!("animation {name}: unsupported animation type")),
        };
        let loop_frame = count(animation, "loop frame index")?;
        if loop_frame >= source.frames {
            return Err(format!("animation {name}: loop frame is outside clip"));
        }
        let index = |field: &str| {
            animation
                .integer(field)
                .and_then(|n| i16::try_from(n).ok())
                .filter(|&n| n >= -1 && (n < 0 || (n as usize) < animations.len()))
                .ok_or_else(|| format!("animation {name}: invalid {field}"))
        };
        let mut clip = node_clip(source, kind)
            .map_err(|why| format!("animation {name}, resource {group}/{member}: {why}"))?;
        for field in [
            "frame events",
            "sound events",
            "effect events",
            "dialogue events",
        ] {
            if let Some(events) = shared.block(field)
                && !events.is_empty()
            {
                clip.gaps.push(format!(
                    "{field}: {} source events require graph-level conversion",
                    events.len()
                ));
            }
        }
        let parent = index("parent animation")?;
        let next = index("next animation")?;
        result.push(NamedClip {
            name,
            kind,
            group,
            member,
            loop_frame,
            source_hz,
            parent,
            next,
            clip,
        });
    }
    Ok(result)
}

fn count(row: &Struct, field: &str) -> Result<usize, String> {
    row.integer(field)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("missing or negative animation {field}"))
}

/// Enumerate every actual pageable resource member, including members reused
/// by more than one graph animation. No generated or donor clip is introduced.
pub fn members(graph: &Tag) -> Result<Vec<Member<'_>>, String> {
    if graph.group != "jmad" {
        return Err("animation source must be jmad".into());
    }
    let groups = graph
        .root
        .block("tag resource groups")
        .ok_or("missing animation resource groups")?;
    let codec_pack = graph
        .root
        .structure("definitions")
        .and_then(|d| d.integer("animation codec pack"))
        .unwrap_or(0);
    let mut result = Vec::new();
    for (group, row) in groups.iter().enumerate() {
        let resource = row
            .structure("tag_resource")
            .ok_or("animation resource is absent or opaque")?;
        let rows = resource
            .block("group_members")
            .ok_or("missing animation resource members")?;
        for (member, row) in rows.iter().enumerate() {
            let sizes = row
                .structure("data sizes")
                .ok_or("missing animation data sizes")?;
            let mut fields = BTreeMap::new();
            for field in &sizes.fields {
                let campaign_evolved_tags::Value::Integer(value) = field.value else {
                    return Err(format!("animation size {} is not an integer", field.name));
                };
                let value = usize::try_from(value)
                    .map_err(|_| format!("negative animation size {}", field.name))?;
                if fields.insert(field.name.clone(), value).is_some() {
                    return Err("duplicate animation size field".into());
                }
            }
            // Pack 6 serializes its first seven sizes in stream order while
            // the reflected packed_data_sizes_struct labels retain flags-first
            // order. Normalize this explicit ABI permutation before interpreting
            // sizes. The full byte sum is invariant and checked below, and each
            // channel stream is subsequently validated by the canonical reader.
            if codec_pack == 6 {
                let old = fields.clone();
                for (semantic, stored) in [
                    ("default_data", "static_node_flags"),
                    ("compressed_data", "animated_node_flags"),
                    ("static_node_flags", "movement_data"),
                    ("animated_node_flags", "pill_offset_data"),
                    ("movement_data", "default_data"),
                    ("pill_offset_data", "uncompressed_data"),
                    ("uncompressed_data", "compressed_data"),
                ] {
                    fields.insert(
                        semantic.into(),
                        *old.get(stored)
                            .ok_or_else(|| format!("codec pack 6 is missing size {stored}"))?,
                    );
                }
            }
            let data = row.data("animation_data").ok_or("missing animation data")?;
            let total = fields
                .values()
                .try_fold(0usize, |n, &size| n.checked_add(size))
                .ok_or("animation section sizes overflow")?;
            if total != data.len() {
                return Err(format!(
                    "animation {group}/{member}: sections total {total}, data has {} bytes",
                    data.len()
                ));
            }
            let nodes = count(row, "node count")?;
            let frames = count(row, "frame count")?;
            if nodes == 0 || nodes > 255 || frames == 0 || frames > i16::MAX as usize {
                return Err(format!(
                    "animation {group}/{member}: unsupported {nodes} nodes, {frames} frames"
                ));
            }
            result.push(Member {
                group,
                member,
                nodes,
                frames,
                movement_type: row
                    .integer("movement_data_type")
                    .ok_or("missing animation movement type")?,
                codec_pack,
                sizes: fields,
                data,
            });
        }
    }
    Ok(result)
}

/// Read compatible little-endian node streams from a source member. This is
/// intentionally separate from graph/mode installation: source constraints,
/// root movement and events must not silently acquire host meanings.
pub fn node_clip(member: &Member<'_>, kind: AnimationType) -> Result<NodeClip, String> {
    let size = |name: &str| {
        member
            .sizes
            .get(name)
            .copied()
            .ok_or_else(|| format!("missing source section {name}"))
    };
    let static_size = size("default_data")?;
    let uncompressed = size("uncompressed_data")?;
    let mut animated_size = size("compressed_data")?;
    if uncompressed != 0 && member.codec_pack != 6 {
        return Err("source uncompressed animation stream is not converted".into());
    }
    if static_size >= 0x8000 {
        return Err("source static stream exceeds canonical signed size".into());
    }
    let static_flags = size("static_node_flags")?;
    let animated_flags = size("animated_node_flags")?;
    // The host adds static flags as a signed byte when locating the next set.
    if static_flags > i8::MAX as usize || animated_flags > u8::MAX as usize {
        return Err("source animation flags exceed canonical sizes".into());
    }
    let mut prefix = [static_size, animated_size, static_flags, animated_flags]
        .into_iter()
        .try_fold(0usize, |n, size| n.checked_add(size))
        .ok_or("source animation prefix overflow")?;
    let mut data = member
        .data
        .get(..prefix)
        .ok_or("source animation channel streams are truncated")?
        .to_vec();
    let mut extra_gaps = Vec::new();
    let mut used_uncompressed = false;
    if animated_size >= 4
        && !matches!(data[static_size], 1..=8)
        && member.codec_pack == 6
        && uncompressed > 0
    {
        // Pack 6 stores its original full-frame codec-2 encoding in segment
        // 6, after streams, flags, movement and pill offsets. It is source
        // data, not a reconstruction or a substituted host animation.
        let at = prefix
            .checked_add(size("movement_data")?)
            .and_then(|at| at.checked_add(member.sizes.get("pill_offset_data").copied()?))
            .ok_or("source uncompressed animation offset overflow")?;
        let end = at
            .checked_add(uncompressed)
            .ok_or("source uncompressed animation range overflow")?;
        let original = member
            .data
            .get(at..end)
            .ok_or("source uncompressed animation encoding is truncated")?;
        if original.len() < 32
            || original[0] != 2
            || original[1..4] != data[static_size + 1..static_size + 4]
        {
            return Err(
                "source alternate encoding is not codec 2 with matching channel counts".into(),
            );
        }
        let codec = data[static_size];
        let mut canonical =
            Vec::with_capacity(static_size + uncompressed + static_flags + animated_flags);
        canonical.extend_from_slice(&data[..static_size]);
        canonical.extend_from_slice(original);
        canonical.extend_from_slice(&data[static_size + animated_size..prefix]);
        data = canonical;
        animated_size = uncompressed;
        prefix = data.len();
        used_uncompressed = true;
        extra_gaps.push(format!("source codec-{codec} channel stream read through its supplied uncompressed codec-2 encoding; no donor animation is used"));
    }
    // A newer pack's unfamiliar empty header is equivalent only if both
    // its channel counts and its complete animated flag set are zero.
    // Never treat a nonempty unfamiliar codec as a host codec.
    if animated_size == 32
        && !matches!(data[static_size], 1..=8)
        && data[static_size + 1..static_size + 4] == [0; 3]
        && animated_flags >= 3 * tags::anim_sample::flag_array_bytes(member.nodes)
        && data[static_size + animated_size + static_flags..prefix]
            .iter()
            .all(|&b| b == 0)
    {
        let codec = data[static_size];
        let empty = tags::anim_write::animated_stream_selected(
            member.frames,
            &Default::default(),
            false,
            |_, _, _| unreachable!("empty source has no channels"),
        );
        if empty.len() != animated_size {
            return Err("canonical empty animation stream size differs".into());
        }
        data[static_size..static_size + animated_size].copy_from_slice(&empty);
        extra_gaps.push(format!("empty source codec-{codec} header normalized to an empty canonical stream; no animated channels are introduced"));
    }
    let sizes = DataSizes {
        static_flags: static_flags as u8,
        animated_flags: animated_flags as u8,
        unknown: [0; 2],
        unknown_4: 0,
        static_size: static_size as u16,
        unknown_8: 0,
        animated_size: u32::try_from(animated_size).map_err(|_| "animated stream size overflow")?,
    };
    let anim = Animation {
        name: StringId::EMPTY,
        node_list_checksum: 0,
        checksums: [0; 2],
        anim_type: kind,
        frame_info_type: 0,
        unknown_12: 0,
        node_count: member.nodes as u8,
        frame_count: member.frames as i16,
        flags: 0,
        unknown_18: [0; 8],
        unknown_20: u32::MAX,
        resource_index: 0,
        data_offset: 0,
        static_pose: -1,
        unknown_2e: 0,
        link_a: -1,
        link_b: -1,
        inline_size: data.len() as u32,
        inline_address: 0,
        sizes,
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        effect_events: Vec::new(),
        extra_block_count: 0,
    };
    let sampled = AnimationClip::new(&anim, data.clone()).map_err(|e| {
        format!(
            "source node stream (static codec {:?}, animated codec {:?}): {e}",
            data.first(),
            if animated_size > 0 {
                data.get(static_size)
            } else {
                None
            }
        )
    })?;
    // Sampling every frame validates all referenced channel keys, not only
    // their headers. Keep the work bound independent of untrusted counts.
    if member
        .frames
        .checked_mul(member.nodes)
        .is_none_or(|n| n > 8_000_000)
    {
        return Err("animation validation exceeds sample budget".into());
    }
    for frame in 0..member.frames {
        let pose = sampled
            .sample_frame(frame)
            .map_err(|e| format!("source frame {frame}: {e}"))?;
        for node in pose.nodes {
            if !node
                .rotation
                .into_iter()
                .chain(node.translation)
                .chain([node.scale])
                .all(f32::is_finite)
            {
                return Err(format!("source frame {frame} has nonfinite transforms"));
            }
        }
    }
    let channel_sections = [
        "default_data",
        "compressed_data",
        "static_node_flags",
        "animated_node_flags",
    ];
    let mut gaps: Vec<_> = member
        .sizes
        .iter()
        .filter(|(name, size)| {
            **size != 0
                && !channel_sections.contains(&name.as_str())
                && !(used_uncompressed && name.as_str() == "uncompressed_data")
        })
        .map(|(name, size)| {
            format!("source {name}: {size} bytes are not applied by the node-channel sampler")
        })
        .collect();
    gaps.extend(extra_gaps);
    if member.movement_type != 0 {
        gaps.push(format!(
            "source movement type {} is not applied",
            member.movement_type
        ));
    }
    Ok(NodeClip {
        frames: member.frames,
        nodes: member.nodes,
        sizes,
        data,
        gaps,
        sampled,
    })
}

#[cfg(test)]
#[path = "animation_tests.rs"]
mod tests;
