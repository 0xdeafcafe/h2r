//! A graph with one animation and no modes, for a script to play by name,
//! and the clips of the map's graphs to make one from. The game's own scenes
//! keep their animations so (docs/apps/studio/cinematics.md, "In a built
//! map").
use content::patch::{OverlayView, Source as _};
use tags::anim::{DataSizes, INHERITANCE_SIZE};
use tags::anim_move;
use tags::anim_sample::AnimationClip;

use super::*;

/// A clip of a graph, decoded.
pub(crate) struct Found {
    pub clip: AnimationClip,
    /// The frame it goes on from when it starts over.
    pub loops_from: usize,
    /// What it moves the object by at each frame, empty for one that
    /// doesn't.
    pub moves: Vec<anim_move::Step>,
    pub nodes: Vec<anim_edit::Node>,
}

/// The animation `name` as the game finds it: in the graph, then in the ones
/// it inherits from. None when none has it.
pub(crate) fn find(cx: &Cx<'_>, graph: TagId, name: &str) -> Result<Option<Found>, String> {
    let own = cx.read_block(graph)?;
    if let Some(found) = find_in(cx, &own, name)? {
        return Ok(Some(found));
    }
    for id in inherited(&own)? {
        if let Some(found) = find_in(cx, &cx.read_block(id)?, name)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The overlay that plays as `action`, where the game looks for a unit's
/// face: `combat:any:any`, then `any:any:any`. None when the graph has none.
pub(super) fn find_overlay(
    cx: &Cx<'_>,
    graph: TagId,
    action: &str,
) -> Result<Option<Found>, String> {
    let own = cx.read_block(graph)?;
    let Some((from, index)) = overlay_row(&own, action, &cx.set.strings)? else {
        return Ok(None);
    };
    // A row names a clip of this graph, or of one it inherits from.
    let graph = match usize::try_from(from) {
        Err(_) => own,
        Ok(i) => {
            let id = inherited_rows(&own)?.get(i).copied();
            let id = id.filter(|id| *id != TagId::NULL);
            cx.read_block(id.ok_or_else(|| format!("it inherits from no graph {i}"))?)?
        }
    };
    let at = index * ANIMATION_SIZE;
    let record = rows(&graph, hdr::ANIMATIONS, ANIMATION_SIZE)?
        .and_then(|r| r.bytes.get(at..at + ANIMATION_SIZE))
        .ok_or_else(|| format!("it plays animation {index}, which the graph hasn't got"))?;
    read(cx, &graph, record, AnimationType::Overlay).map(Some)
}

/// The graph and the clip an overlay action names.
fn overlay_row(
    graph: &Block,
    action: &str,
    strings: &[Option<String>],
) -> Result<Option<(i16, usize)>, String> {
    // The row called `name`, and the rows `at` in it.
    let into = |list: &Block, stride: usize, name: &str, at: usize, of: usize| {
        let Some(row) = named(list, stride, name, strings)? else {
            return Ok::<_, String>(None);
        };
        Ok(rows(list, row + at, of)?.cloned())
    };
    let Some(modes) = rows(graph, hdr::MODES, MODE_SIZE)? else {
        return Ok(None);
    };
    for mode in ["combat", "any"] {
        let Some(classes) = into(modes, MODE_SIZE, mode, 4, CLASS_SIZE)? else {
            continue;
        };
        let Some(types) = into(&classes, CLASS_SIZE, "any", 4, TYPE_SIZE)? else {
            continue;
        };
        let Some(overlays) = into(&types, TYPE_SIZE, "any", 0xc, ACTION_SIZE)? else {
            continue;
        };
        if let Some(at) = named(&overlays, ACTION_SIZE, action, strings)? {
            let row = &overlays.bytes;
            return Ok(Some((half(row, at + 4) as i16, half(row, at + 6).into())));
        }
    }
    Ok(None)
}

/// The graphs a graph takes more animations from.
pub(crate) fn inherited(graph: &Block) -> Result<Vec<TagId>, String> {
    let mut ids = inherited_rows(graph)?;
    ids.retain(|id| *id != TagId::NULL);
    Ok(ids)
}

/// The same, with the null ones, by their place in the graph's list.
fn inherited_rows(graph: &Block) -> Result<Vec<TagId>, String> {
    let Some(list) = rows(graph, hdr::INHERITANCE, INHERITANCE_SIZE)? else {
        return Ok(Vec::new());
    };
    let ids = (0..list.bytes.len())
        .step_by(INHERITANCE_SIZE)
        .map(|at| match fixup(list, at) {
            Some(FixupKind::TagRef(id)) => *id,
            Some(_) => TagId::NULL,
            None => TagId(word(&list.bytes, at + 4)),
        });
    Ok(ids.collect())
}

fn find_in(cx: &Cx<'_>, graph: &Block, name: &str) -> Result<Option<Found>, String> {
    let Some(records) = rows(graph, hdr::ANIMATIONS, ANIMATION_SIZE)? else {
        return Ok(None);
    };
    for at in (0..records.bytes.len()).step_by(ANIMATION_SIZE) {
        let found = row_name(records, at, &cx.set.strings)?;
        if found.is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            let record = &records.bytes[at..at + ANIMATION_SIZE];
            return read(cx, graph, record, AnimationType::Base).map(Some);
        }
    }
    Ok(None)
}

fn read(cx: &Cx<'_>, graph: &Block, record: &[u8], want: AnimationType) -> Result<Found, String> {
    let anim = animation(record);
    if anim.anim_type != want {
        return Err(match want {
            AnimationType::Overlay => "it doesn't go over another animation".into(),
            _ => "it only goes over another animation".into(),
        });
    }
    if !anim.in_resource() {
        return Err("the animation has inline data".into());
    }
    let resources = rows(graph, hdr::RESOURCES, RESOURCE_SIZE)?;
    let at = anim.resource_index as usize * RESOURCE_SIZE;
    let resources = resources
        .filter(|r| at + RESOURCE_SIZE <= r.bytes.len())
        .ok_or_else(|| format!("animation resource {} is missing", anim.resource_index))?;
    let len = AnimationClip::declared_len(&anim).map_err(|e| e.to_string())?;
    let len = len + usize::from(half(record, MOVEMENT_SIZE));
    let end = (anim.data_offset as usize).checked_add(len);
    if end.is_none_or(|end| end > word(&resources.bytes, at + 4) as usize) {
        return Err("its data ends after its resource".into());
    }
    let raw = match fixup(resources, at + 8) {
        Some(FixupKind::Raw(raw)) => *raw,
        None => RawPointer::decode(word(&resources.bytes, at + 8)).map_or(RawRef::Null, |p| {
            RawRef::External {
                file: p.file,
                offset: p.offset,
            }
        }),
        _ => return Err("its resource pointer is invalid".into()),
    };
    let bytes = raw_bytes(cx, raw, anim.data_offset, len)?;
    let own = Animation {
        data_offset: 0,
        ..anim.clone()
    };
    let moves = anim_move::steps(&own, &bytes).map_err(|e| e.to_string())?;
    let clip = AnimationClip::new(&anim, bytes).map_err(|e| e.to_string())?;
    if clip.is_aim_grid() {
        return Err("it is a grid of aims, which has no time".into());
    }
    let nodes = skeleton(graph, &cx.set.strings)?;
    if nodes.len() != clip.node_count() {
        return Err(format!(
            "it moves {} nodes, and its graph has {}",
            clip.node_count(),
            nodes.len()
        ));
    }
    let loops_from = (half(record, LOOP_FRAME) as i16).max(0) as usize;
    Ok(Found {
        loops_from: loops_from.min(clip.frame_count() - 1),
        clip,
        moves,
        nodes,
    })
}

/// What of a record its clip is read by.
fn animation(record: &[u8]) -> Animation {
    Animation {
        name: StringId(0),
        node_list_checksum: word(record, 4),
        checksums: [0; 2],
        anim_type: AnimationType::from_u8(record[ANIM_TYPE]),
        frame_info_type: record[FRAME_INFO],
        unknown_12: record[BLEND_SCREEN],
        node_count: record[NODE_COUNT],
        frame_count: half(record, FRAME_COUNT) as i16,
        flags: half(record, FLAGS),
        unknown_18: [0; 8],
        unknown_20: 0,
        resource_index: word(record, RESOURCE_INDEX),
        data_offset: word(record, DATA_OFFSET),
        static_pose: -1,
        unknown_2e: half(record, LOOP_FRAME),
        link_a: -1,
        link_b: -1,
        inline_size: 0,
        inline_address: 0,
        sizes: DataSizes {
            static_flags: record[STATIC_FLAGS],
            animated_flags: record[ANIMATED_FLAGS],
            unknown: half(record, MOVEMENT_SIZE).to_le_bytes(),
            unknown_4: 0,
            static_size: half(record, STATIC_SIZE),
            unknown_8: 0,
            animated_size: word(record, ANIMATED_SIZE),
        },
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        effect_events: Vec::new(),
        extra_block_count: 0,
    }
}

/// A graph's skeleton.
pub(crate) fn nodes(cx: &Cx<'_>, graph: TagId) -> Result<Vec<anim_edit::Node>, String> {
    skeleton(&cx.read_block(graph)?, &cx.set.strings)
}

pub(super) fn skeleton(graph: &Block, strings: &[Option<String>]) -> Result<Vec<anim_edit::Node>, String> {
    let nodes = rows(graph, hdr::NODES, NODE_SIZE)?.ok_or("the graph has no skeleton")?;
    (0..nodes.bytes.len())
        .step_by(NODE_SIZE)
        .map(|at| {
            Ok(anim_edit::Node {
                name: row_name(nodes, at, strings)?.map(str::to_owned),
                parent: half(&nodes.bytes, at + 8) as i16,
            })
        })
        .collect()
}

/// `len` bytes of a resource of this map, `from` in.
pub(crate) fn raw_bytes(cx: &Cx<'_>, raw: RawRef, from: u32, len: usize) -> Result<Vec<u8>, String> {
    const HEADER: u64 = 0x800;
    let past = || "its resource ends after the map does".to_owned();
    let from = u64::from(from);
    let slice = |bytes: &[u8], at: u64| {
        let at = usize::try_from(at).ok()?;
        Some(bytes.get(at..at.checked_add(len)?)?.to_vec())
    };
    let offset = match raw {
        RawRef::Local(id) => {
            let blob = cx.set.raw.get(id.0).ok_or_else(past)?;
            return slice(&blob.bytes, from).ok_or_else(past);
        }
        RawRef::External {
            file: ResourceFile::Local,
            offset,
        } => u64::from(offset) + from,
        RawRef::External { .. } => return Err("its resource is in a shared cache".into()),
        RawRef::Null => return Err("it has no resource".into()),
    };
    let pinned = cx.set.pinned.as_ref().ok_or_else(past)?;
    if pinned.file_in_source == 0 {
        let at = offset.checked_sub(HEADER).ok_or_else(past)?;
        return slice(&pinned.file, at).ok_or_else(past);
    }
    // The map's raw data stays in the file it is built over.
    let mut base = cx.base.ok_or("the map's own file isn't at hand")?;
    let mut bytes = vec![0; len];
    let read = match &cx.state.snapshot_over {
        Some(overlay) => OverlayView {
            overlay,
            base: &mut base,
        }
        .read_exact_at(offset, &mut bytes),
        None => base.read_exact_at(offset, &mut bytes),
    };
    read.map_err(|e| format!("reading its resource: {e}"))?;
    Ok(bytes)
}

/// Adds the graph `path`, on the skeleton of the graph `like`, with `doc` as
/// its only animation, which moves whoever plays it by `moves`, a step a
/// frame or none at all.
pub(crate) fn install(
    cx: &mut Cx<'_>,
    path: &str,
    like: TagId,
    doc: &AnimDoc,
    moves: &[anim_move::Step],
) -> Result<(), String> {
    let from = cx.read_owned_block(like)?;
    let mut graph = bare(&from)?;
    let checksum = rows(&from, hdr::ANIMATIONS, ANIMATION_SIZE)?
        .filter(|r| !r.bytes.is_empty())
        .map_or(0, |r| word(&r.bytes, 4));
    let mut encoded = encode(doc, ClipKind::Base)?;
    let (kind, moves) = anim_move::write(moves);
    let size = u16::try_from(moves.len()).map_err(|_| {
        let frame = moves.len() / doc.frames();
        let most = usize::from(u16::MAX) / frame;
        format!(
            "its {} frames move the actor, and the game reads the moves of {most} at the most",
            doc.frames()
        )
    })?;
    encoded.bytes.extend(moves);
    let key = Cx::key(JMAD, path);
    let id = cx.add_tag(&key, Block::zeroed(HEADER_SIZE))?;
    let raw = RawRef::Local(cx.set.add_raw(encoded.bytes.clone(), RAW_ALIGN));
    let resource = install_resource(&mut graph, id, &encoded, raw, None)?;
    let mut record = new_record(doc.name(), checksum, ClipKind::Base);
    install_stream(&mut record, 0, doc, &encoded, resource);
    record.bytes[FRAME_INFO] = kind;
    record.put_u16(MOVEMENT_SIZE, size);
    let (count, records) = rows_mut(&mut graph, hdr::ANIMATIONS, ANIMATION_SIZE)?;
    append(count, records, record);
    cx.write_block(id, &key, graph)
}

/// The skeleton and the header of a graph, without anything it plays.
fn bare(from: &Block) -> Result<Block, String> {
    const KEPT: [usize; 2] = [hdr::NODES, hdr::NAME_PAIRS];
    const LEFT: [usize; 10] = [
        hdr::SOUND_REFS,
        hdr::EFFECT_REFS,
        hdr::BLEND_SCREENS,
        hdr::ANIMATIONS,
        hdr::MODES,
        hdr::UNMODELLED_A,
        hdr::UNMODELLED_B,
        hdr::INHERITANCE,
        hdr::RESOURCES,
        hdr::STATIC_POSES,
    ];
    let header = from
        .bytes
        .get(..HEADER_SIZE)
        .ok_or("the graph header is truncated")?;
    let mut graph = Block::new(header.to_vec()).aligned(from.align);
    for at in LEFT {
        graph.put_u32(at, 0).put_u32(at + 4, 0);
    }
    // It inherits from nothing.
    graph.tag_ref(0, TagId::NULL);
    for (at, stride) in KEPT.into_iter().zip([NODE_SIZE, 8]) {
        if let Some(child) = rows(from, at, stride)? {
            let mut child = child.clone();
            child.share = None;
            let count = child.bytes.len() / stride;
            graph.block(at as u32, count as u32, child);
        }
    }
    Ok(graph)
}
