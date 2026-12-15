//! An animation graph (`jmad`) between its Xbox cache form and its Halo 2
//! Vista form, on loose tag trees ([`crate::repo::LooseTag`]).
//!
//! The Xbox form keeps every animation's codec bytes in raw resource
//! groups (root `+0xac`), each animation naming a group and an offset in
//! it. The Vista/MCC form holds each animation's bytes inline, as a data
//! reference at element `+0x28`, and has no groups. [`to_vista_mcc`] cuts each
//! animation out of its group; [`from_vista_mcc`] packs them back into groups.
//! The field moves and their evidence are in
//! `docs/formats/tags/animation.md`, "Vista/MCC form".
use std::collections::HashMap;

use crate::bytes::{put_u16, put_u32, u16_at, u32_at};
use crate::repo::{Body, Error, LooseTag, Node, Origin, RawRes, Result, Tree, Value, sha256};

/// Root size of the Xbox form.
pub const XBOX_ROOT_SIZE: u32 = 0xbc;
/// Root size of the Vista/MCC form: the Xbox root without its last two blocks.
pub const VISTA_MCC_ROOT_SIZE: u32 = 0xac;
/// Animation element size of the Xbox form.
pub const XBOX_ANIMATION_SIZE: u32 = 0x6c;
/// Animation element size of the Vista/MCC form.
pub const VISTA_MCC_ANIMATION_SIZE: u32 = 0x60;
/// Resource group element size (Xbox form only).
pub const GROUP_SIZE: u32 = 0x14;
/// Largest group [`from_vista_mcc`] fills before it starts another. An animation
/// larger than this gets a group of its own.
pub const GROUP_CAP: usize = 0x8000;
/// Alignment of each animation's bytes inside a group, and of a Vista/MCC data
/// reference.
pub const DATA_ALIGN: usize = 16;

/// Root offsets.
mod root_at {
    /// Private flags byte; [`super::ROOT_FLAG_GROUPS`] is set on the Xbox form.
    pub const PRIVATE_FLAGS: usize = 0x9;
    pub const ANIMATIONS: u32 = 0x2c;
    pub const MODES: u32 = 0x34;
    /// Xbox form only: resource groups.
    pub const GROUPS: u32 = 0xac;
    /// Xbox form only: static poses.
    pub const STATIC_POSES: u32 = 0xb4;
}

/// Set in root `+0x9` on the Xbox form, clear on the Vista/MCC form.
pub const ROOT_FLAG_GROUPS: u8 = 0x10;
/// Set in animation `+0x16` when the bytes live in a group (Xbox form),
/// clear on the Vista/MCC form.
pub const ANIMATION_FLAG_GROUPS: u8 = 0x10;

/// Animation element offsets of the Xbox form.
mod xbox {
    pub const FLAGS: usize = 0x16;
    /// u32, the parent graph index; -1 on what [`super::from_vista_mcc`] writes.
    pub const PARENT_GRAPH: usize = 0x20;
    pub const GROUP: usize = 0x24;
    pub const OFFSET: usize = 0x28;
    /// i16 static pose index, -1 for none.
    pub const STATIC_POSE: usize = 0x2c;
    /// Inline data (size, address), unused on the Xbox form.
    pub const INLINE: usize = 0x34;
    pub const SIZES: usize = 0x3c;
}

/// Animation element offsets of the Vista/MCC form.
mod pc {
    pub const FLAGS: usize = 0x16;
    /// Two bytes of padding after the next-variant index.
    pub const PAD: usize = 0x26;
    pub const DATA: u32 = 0x28;
    pub const SIZES: usize = 0x30;
}

/// Element bytes that move unchanged: (Xbox offset, Vista/MCC offset, length).
const BYTE_MOVES: [(usize, usize, usize); 4] = [
    // name, checksums, type, frame info, blend screen, node count, frame
    // count, flags, playback flags, compression, weight
    (0x00, 0x00, 0x20),
    // loop frame, previous and next variant
    (0x2e, 0x20, 0x06),
    // data sizes
    (0x3c, 0x30, 0x10),
    // frame, sound and effect events, object-space parent nodes
    (0x4c, 0x40, 0x20),
];

/// Element layout fields that move: (Xbox offset, Vista/MCC offset).
const FIELD_MOVES: [(u32, u32); 5] = [
    (0x00, 0x00), // name (string ID)
    (0x4c, 0x40), // frame events
    (0x54, 0x48), // sound events
    (0x5c, 0x50), // effect events
    (0x64, 0x58), // object-space parent nodes
];

/// The Xbox form of `tag` in its Vista/MCC form: each animation's bytes cut out
/// of its resource group and held inline at element `+0x28`. `raw` gives
/// a group's bytes; a group it cannot give is refused. The groups, the
/// static poses and the weapon types' precache lists (which name groups)
/// are dropped, with the element fields that only the Xbox form has
/// (parent graph index, group, offset, static pose index).
pub fn to_vista_mcc(
    tag: &LooseTag,
    raw: &mut dyn FnMut(&RawRes) -> Option<Vec<u8>>,
) -> Result<LooseTag> {
    let t = tree_of(tag)?;
    let what = |m: String| Error::Invalid(format!("jmad {}: {m}", tag.key));
    let root = sized(t, 0, XBOX_ROOT_SIZE, "root").map_err(what)?;
    if root.count != 1 {
        return Err(what(format!("root has {} elements", root.count)));
    }
    let groups = read_groups(t, root, raw).map_err(what)?;
    let mut nodes = t.nodes.clone();

    // Root: everything below +0xac stays where it is.
    let mut r = root.clone();
    r.bytes.truncate(VISTA_MCC_ROOT_SIZE as usize);
    r.bytes[root_at::PRIVATE_FLAGS] &= !ROOT_FLAG_GROUPS;
    r.size = VISTA_MCC_ROOT_SIZE;
    let mut fields = Vec::new();
    for (o, v) in &root.fields {
        match *o {
            o if o < VISTA_MCC_ROOT_SIZE => fields.push((o, v.clone())),
            root_at::GROUPS | root_at::STATIC_POSES => {}
            o => return Err(what(format!("root field at +{o:#x} has no Vista/MCC offset"))),
        }
    }
    r.fields = fields;

    if let Some(a) = child(root, 0, root_at::ANIMATIONS) {
        let old = sized(t, a, XBOX_ANIMATION_SIZE, "animations").map_err(what)?;
        let mut new = Node {
            bytes: vec![0; old.count as usize * VISTA_MCC_ANIMATION_SIZE as usize],
            count: old.count,
            size: VISTA_MCC_ANIMATION_SIZE,
            align: old.align,
            fields: Vec::new(),
        };
        for i in 0..old.count as usize {
            let (x, p) = (i * XBOX_ANIMATION_SIZE as usize, i * VISTA_MCC_ANIMATION_SIZE as usize);
            let e = &old.bytes[x..x + XBOX_ANIMATION_SIZE as usize];
            let what = |m: String| what(format!("animation {i}: {m}"));
            if e[xbox::FLAGS] & ANIMATION_FLAG_GROUPS == 0 {
                return Err(what(format!(
                    "flag {ANIMATION_FLAG_GROUPS:#x} at +{:#x} is clear: its bytes are not in a resource group",
                    xbox::FLAGS
                )));
            }
            if e[xbox::INLINE..xbox::INLINE + 8].iter().any(|&b| b != 0) {
                return Err(what(format!("inline data at +{:#x} has no Vista/MCC offset", xbox::INLINE)));
            }
            let g = u32_at(e, xbox::GROUP) as usize;
            let at = u32_at(e, xbox::OFFSET) as usize;
            let len = data_len(&e[xbox::SIZES..xbox::SIZES + 16]);
            let group = groups
                .get(g)
                .ok_or_else(|| what(format!("resource group {g} of {}", groups.len())))?
                .as_ref()
                .ok_or_else(|| what(format!("resource group {g} has no raw resource")))?;
            let blob = at
                .checked_add(len)
                .and_then(|end| group.get(at..end))
                .ok_or_else(|| {
                    what(format!(
                        "{len:#x} bytes at {at:#x} run past resource group {g} ({:#x} bytes)",
                        group.len()
                    ))
                })?;
            let b = &mut new.bytes[p..p + VISTA_MCC_ANIMATION_SIZE as usize];
            for (xo, po, n) in BYTE_MOVES {
                b[po..po + n].copy_from_slice(&e[xo..xo + n]);
            }
            b[pc::FLAGS] &= !ANIMATION_FLAG_GROUPS;
            put_u32(b, pc::DATA as usize, len as u32);
            for (o, v) in &old.fields {
                let Some(rel) = o.checked_sub(x as u32).filter(|&r| r < XBOX_ANIMATION_SIZE) else {
                    continue;
                };
                let to = FIELD_MOVES
                    .iter()
                    .find(|(xo, _)| *xo == rel)
                    .map(|(_, po)| *po)
                    .ok_or_else(|| what(format!("field at +{rel:#x} has no Vista/MCC offset")))?;
                new.fields.push((p as u32 + to, v.clone()));
            }
            nodes.push(Node {
                bytes: blob.to_vec(),
                count: len as u32,
                size: 1,
                align: DATA_ALIGN as u32,
                fields: Vec::new(),
            });
            new.fields.push((p as u32 + pc::DATA, Value::Data(nodes.len() as u32 - 1)));
        }
        new.fields.sort_by_key(|f| f.0);
        nodes[a as usize] = new;
    }
    for ty in weapon_types(t, root).map_err(what)? {
        clear_precache(&mut nodes[ty as usize]);
    }
    nodes[0] = r;
    let (nodes, raws) = compact(nodes, &t.raws).map_err(what)?;
    Ok(LooseTag {
        key: tag.key.clone(),
        body: Body::Tree(Tree {
            region: t.region,
            nodes,
            raws,
            losses: t.losses.clone(),
            format: t.format,
        }),
    })
}

/// The Vista/MCC form of `tag` in its Xbox form, and the bytes of the resource
/// groups that form's `Value::Raw` fields name, in the order of the tree's
/// raws. Animations go into groups in animation order, each at the next
/// 16-byte boundary; a group takes animations until the next would end
/// past [`GROUP_CAP`]. Each group is a local raw resource owned by the tag.
/// Fields only the Xbox form has are written as none: parent graph index
/// -1, static pose index -1, no static poses, empty precache lists.
pub fn from_vista_mcc(tag: &LooseTag) -> Result<(LooseTag, Vec<Vec<u8>>)> {
    let t = tree_of(tag)?;
    let what = |m: String| Error::Invalid(format!("jmad {}: {m}", tag.key));
    let root = sized(t, 0, VISTA_MCC_ROOT_SIZE, "root").map_err(what)?;
    if root.count != 1 {
        return Err(what(format!("root has {} elements", root.count)));
    }
    if !t.raws.is_empty() {
        return Err(what(format!("the Vista/MCC form names {} raw resources", t.raws.len())));
    }
    let mut nodes = t.nodes.clone();
    let mut groups: Vec<Vec<u8>> = Vec::new();

    if let Some(a) = child(root, 0, root_at::ANIMATIONS) {
        let old = sized(t, a, VISTA_MCC_ANIMATION_SIZE, "animations").map_err(what)?;
        let mut new = Node {
            bytes: vec![0; old.count as usize * XBOX_ANIMATION_SIZE as usize],
            count: old.count,
            size: XBOX_ANIMATION_SIZE,
            align: old.align,
            fields: Vec::new(),
        };
        for i in 0..old.count as usize {
            let (p, x) = (i * VISTA_MCC_ANIMATION_SIZE as usize, i * XBOX_ANIMATION_SIZE as usize);
            let e = &old.bytes[p..p + VISTA_MCC_ANIMATION_SIZE as usize];
            let what = |m: String| what(format!("animation {i}: {m}"));
            if u16_at(e, pc::PAD) != 0 {
                return Err(what(format!("padding at +{:#x} is not zero", pc::PAD)));
            }
            let data = child(old, p as u32, pc::DATA)
                .ok_or_else(|| what(format!("no data at +{:#x}", pc::DATA)))?;
            let blob = &t
                .nodes
                .get(data as usize)
                .ok_or_else(|| what(format!("data node {data} out of range")))?
                .bytes;
            let len = data_len(&e[pc::SIZES..pc::SIZES + 16]);
            if blob.len() != len {
                return Err(what(format!(
                    "{:#x} data bytes, its sizes at +{:#x} give {len:#x}",
                    blob.len(),
                    pc::SIZES
                )));
            }
            let start = groups.last().map_or(0, |g| g.len().next_multiple_of(DATA_ALIGN));
            if groups.is_empty() || (start > 0 && start + len > GROUP_CAP) {
                groups.push(Vec::new());
            }
            let g = groups.len() - 1;
            let group = &mut groups[g];
            let at = group.len().next_multiple_of(DATA_ALIGN);
            group.resize(at, 0);
            group.extend_from_slice(blob);

            let b = &mut new.bytes[x..x + XBOX_ANIMATION_SIZE as usize];
            for (xo, po, n) in BYTE_MOVES {
                b[xo..xo + n].copy_from_slice(&e[po..po + n]);
            }
            b[xbox::FLAGS] |= ANIMATION_FLAG_GROUPS;
            put_u32(b, xbox::PARENT_GRAPH, u32::MAX);
            put_u32(b, xbox::GROUP, g as u32);
            put_u32(b, xbox::OFFSET, at as u32);
            put_u16(b, xbox::STATIC_POSE, u16::MAX);
            for (o, v) in &old.fields {
                let Some(rel) = o.checked_sub(p as u32).filter(|&r| r < VISTA_MCC_ANIMATION_SIZE) else {
                    continue;
                };
                if rel == pc::DATA {
                    continue;
                }
                let to = FIELD_MOVES
                    .iter()
                    .find(|(_, po)| *po == rel)
                    .map(|(xo, _)| *xo)
                    .ok_or_else(|| what(format!("field at +{rel:#x} has no Xbox offset")))?;
                new.fields.push((x as u32 + to, v.clone()));
            }
        }
        nodes[a as usize] = new;
    }

    // Root: the Vista/MCC root, then the groups and an empty static pose block.
    let mut r = root.clone();
    r.bytes.resize(XBOX_ROOT_SIZE as usize, 0);
    r.bytes[root_at::PRIVATE_FLAGS] |= ROOT_FLAG_GROUPS;
    r.size = XBOX_ROOT_SIZE;
    if let Some((o, _)) = r.fields.iter().find(|(o, _)| *o >= VISTA_MCC_ROOT_SIZE) {
        return Err(what(format!("root field at +{o:#x} past the Vista/MCC root")));
    }
    let mut raws = Vec::new();
    if !groups.is_empty() {
        let mut res = Node {
            bytes: vec![0; groups.len() * GROUP_SIZE as usize],
            count: groups.len() as u32,
            size: GROUP_SIZE,
            align: 4,
            fields: Vec::new(),
        };
        for (i, g) in groups.iter().enumerate() {
            let e = i * GROUP_SIZE as usize;
            put_u32(&mut res.bytes, e + 4, g.len() as u32);
            put_u32(&mut res.bytes, e + 0xc, u32::MAX);
            put_u32(&mut res.bytes, e + 0x10, 1);
            res.fields.push((e as u32, Value::Ref(tag.key.clone())));
            res.fields.push((e as u32 + 8, Value::Raw(i as u32)));
            raws.push(RawRes {
                origin: Origin::Local,
                len: g.len() as u32,
                hash: sha256(g),
            });
        }
        nodes.push(res);
        put_u32(&mut r.bytes, root_at::GROUPS as usize, groups.len() as u32);
        r.fields.push((root_at::GROUPS, Value::Block(nodes.len() as u32 - 1)));
    }
    for ty in weapon_types(t, root).map_err(what)? {
        clear_precache(&mut nodes[ty as usize]);
    }
    nodes[0] = r;
    let (nodes, raws) = compact(nodes, &raws).map_err(what)?;
    Ok((
        LooseTag {
            key: tag.key.clone(),
            body: Body::Tree(Tree {
                region: t.region,
                nodes,
                raws,
                losses: t.losses.clone(),
                format: t.format,
            }),
        },
        groups,
    ))
}

/// Bytes of an animation's data: the sum of the seven sizes in the 16
/// bytes at element `+0x3c` (Xbox) or `+0x30` (Vista/MCC).
pub fn data_len(sizes: &[u8]) -> usize {
    usize::from(sizes[0])
        + usize::from(sizes[1])
        + usize::from(u16_at(sizes, 2))
        + usize::from(u16_at(sizes, 4))
        + usize::from(u16_at(sizes, 6))
        + u32_at(sizes, 8) as usize
        + u32_at(sizes, 0xc) as usize
}

fn tree_of(tag: &LooseTag) -> Result<&Tree> {
    match &tag.body {
        Body::Tree(t) => Ok(t),
        Body::Alias { owner, .. } => Err(Error::Invalid(format!(
            "jmad {}: an alias of {owner} has no tree to convert",
            tag.key
        ))),
    }
}

/// Node `i` of `t`, checked to have elements of `size` bytes.
fn sized<'a>(t: &'a Tree, i: u32, size: u32, name: &str) -> std::result::Result<&'a Node, String> {
    let n = t
        .nodes
        .get(i as usize)
        .ok_or_else(|| format!("{name}: node {i} of {}", t.nodes.len()))?;
    if n.size != size || n.bytes.len() != n.count as usize * size as usize {
        return Err(format!(
            "{name}: {} elements of {:#x} bytes in {:#x} bytes, expected elements of {size:#x}",
            n.count,
            n.size,
            n.bytes.len()
        ));
    }
    Ok(n)
}

/// The node a block or data field at `base + off` of `n` names.
fn child(n: &Node, base: u32, off: u32) -> Option<u32> {
    n.fields.iter().find_map(|(o, v)| match v {
        Value::Block(c) | Value::Data(c) if *o == base + off => Some(*c),
        _ => None,
    })
}

/// Each resource group's bytes, `None` for an element with no raw pointer.
fn read_groups(
    t: &Tree,
    root: &Node,
    raw: &mut dyn FnMut(&RawRes) -> Option<Vec<u8>>,
) -> std::result::Result<Vec<Option<Vec<u8>>>, String> {
    let Some(gi) = child(root, 0, root_at::GROUPS) else {
        return Ok(Vec::new());
    };
    let gn = sized(t, gi, GROUP_SIZE, "resource groups")?;
    let mut out = Vec::with_capacity(gn.count as usize);
    for g in 0..gn.count {
        let ptr = g * GROUP_SIZE + 8;
        let Some(r) = gn.fields.iter().find_map(|(o, v)| match v {
            Value::Raw(r) if *o == ptr => Some(*r),
            _ => None,
        }) else {
            out.push(None);
            continue;
        };
        let res = t
            .raws
            .get(r as usize)
            .ok_or_else(|| format!("resource group {g}: raw {r} of {}", t.raws.len()))?;
        let bytes = raw(res).ok_or_else(|| {
            format!(
                "resource group {g}: raw resource {} ({:#x} bytes) is missing",
                res.hex(),
                res.len
            )
        })?;
        if bytes.len() != res.len as usize {
            return Err(format!(
                "resource group {g}: raw resource {} gave {:#x} bytes, expected {:#x}",
                res.hex(),
                bytes.len(),
                res.len
            ));
        }
        out.push(Some(bytes));
    }
    Ok(out)
}

/// The weapon type nodes: root `+0x34` modes, mode `+4` classes, class
/// `+4` types (strides `0x14`, `0x14`).
fn weapon_types(t: &Tree, root: &Node) -> std::result::Result<Vec<u32>, String> {
    const MODE: u32 = 0x14;
    const CLASS: u32 = 0x14;
    const TYPE: u32 = 0x34;
    let mut out = Vec::new();
    let Some(m) = child(root, 0, root_at::MODES) else {
        return Ok(out);
    };
    let modes = sized(t, m, MODE, "modes")?;
    for i in 0..modes.count {
        let Some(c) = child(modes, i * MODE, 4) else { continue };
        let classes = sized(t, c, CLASS, "classes")?;
        for j in 0..classes.count {
            let Some(ty) = child(classes, j * CLASS, 4) else { continue };
            sized(t, ty, TYPE, "weapon types")?;
            if !out.contains(&ty) {
                out.push(ty);
            }
        }
    }
    Ok(out)
}

/// Empties a weapon type node's precache lists (`+0x24`, `+0x2c`): they
/// name resource groups, which only the Xbox form has.
fn clear_precache(types: &mut Node) {
    const TYPE: usize = 0x34;
    for i in 0..types.count as usize {
        for off in [0x24, 0x2c] {
            let at = i * TYPE + off;
            types.bytes[at..at + 8].fill(0);
            types.fields.retain(|(o, _)| *o as usize != at);
        }
    }
}

/// The tree reachable from node 0, nodes renumbered in depth-first order
/// (fields in offset order), and the raws it names in the order first
/// named. Nodes and raws nothing reaches are dropped.
fn compact(nodes: Vec<Node>, raws: &[RawRes]) -> std::result::Result<(Vec<Node>, Vec<RawRes>), String> {
    struct Walk<'a> {
        old: Vec<Option<Node>>,
        raws: &'a [RawRes],
        out: Vec<Node>,
        map: HashMap<u32, u32>,
        out_raws: Vec<RawRes>,
        raw_map: HashMap<u32, u32>,
    }
    impl Walk<'_> {
        fn visit(&mut self, i: u32) -> std::result::Result<u32, String> {
            if let Some(&n) = self.map.get(&i) {
                return Ok(n);
            }
            let mut node = self
                .old
                .get_mut(i as usize)
                .and_then(Option::take)
                .ok_or_else(|| format!("node {i} out of range"))?;
            let at = self.out.len() as u32;
            self.map.insert(i, at);
            self.out.push(Node::default());
            node.fields.sort_by_key(|f| f.0);
            for (_, v) in &mut node.fields {
                match v {
                    Value::Block(c) | Value::Data(c) => *c = self.visit(*c)?,
                    Value::Raw(r) => {
                        let n = match self.raw_map.get(r) {
                            Some(&n) => n,
                            None => {
                                let res = self
                                    .raws
                                    .get(*r as usize)
                                    .ok_or_else(|| format!("raw {r} out of range"))?;
                                let n = self.out_raws.len() as u32;
                                self.out_raws.push(res.clone());
                                self.raw_map.insert(*r, n);
                                n
                            }
                        };
                        *r = n;
                    }
                    Value::Ref(_) | Value::String(_) | Value::Bsp => {}
                }
            }
            self.out[at as usize] = node;
            Ok(at)
        }
    }
    let mut w = Walk {
        old: nodes.into_iter().map(Some).collect(),
        raws,
        out: Vec::new(),
        map: HashMap::new(),
        out_raws: Vec::new(),
        raw_map: HashMap::new(),
    };
    w.visit(0)?;
    Ok((w.out, w.out_raws))
}
