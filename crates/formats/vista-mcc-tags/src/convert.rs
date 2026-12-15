//! A whole tag ([`LooseTag`]) between this repository's Xbox layouts and
//! the Halo 2 Vista and MCC layouts, either way, driven by the edit
//! table ([`Table`]).
//!
//! The tree is walked from the root with the path of block field offsets
//! (source-layout offsets, as the table names them). Each node the table
//! has an edit for has every element moved ([`convert_element`],
//! [`revert_element`]), every field moved with the span that holds it, and
//! its element size changed. A field no span holds is dropped with the
//! nodes below it. MCC is the Vista edit, then the MCC edit; back from MCC
//! undoes them in the other order. `jmad` goes through [`tags::vista_mcc_anim`].
//!
//! See `docs/formats/tags/vista-mcc-layouts.md`, "Converting a tag".

use crate::{Edit, Table, convert_element, kind_word, path_text, revert_element};
use map::FourCC;
use vista_mcc_map::VistaMccKind;
use std::collections::{BTreeMap, HashMap};
use tags::vista_mcc_anim;
use tags::repo::{Body, Error, LooseTag, Node, RawRes, Result, TagKey, Tree, Value};
use tags::schema::{Field, hex_fourcc};

/// The animation graph group, converted by [`tags::vista_mcc_anim`].
pub const JMAD: FourCC = FourCC(*b"jmad");
/// The UI widget group, whose Vista root gains a mouse cursor reference.
pub const WGIT: FourCC = FourCC(*b"wgit");
/// The mouse cursor group.
pub const MCSR: FourCC = FourCC(*b"mcsr");
/// Where the Vista `wgit` root holds its cursor reference.
pub const WGIT_CURSOR_AT: u32 = 0x68;
/// The cursor a converted Vista `wgit` names.
pub const WGIT_CURSOR: &str = "cursors\\default\\default";

/// A converted tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Converted {
    /// The tag in the target layout.
    pub tag: LooseTag,
    /// Bytes of the raw resources the conversion made, in the order of the
    /// tree's raws (an Xbox `jmad`'s resource groups). Empty for most groups.
    pub raws: Vec<Vec<u8>>,
}

/// `tag`, in the Xbox layout, in the `kind` layout, by the checked-in
/// table. `raw` gives a raw resource's bytes (a `jmad`'s resource groups).
pub fn to_vista_mcc(
    tag: &LooseTag,
    kind: VistaMccKind,
    raw: &mut dyn FnMut(&RawRes) -> Option<Vec<u8>>,
) -> Result<Converted> {
    to_vista_mcc_with(Table::builtin(), tag, kind, raw)
}

/// `tag`, in the `kind` layout, in the Xbox layout, by the checked-in table.
pub fn to_xbox(tag: &LooseTag, kind: VistaMccKind) -> Result<Converted> {
    to_xbox_with(Table::builtin(), tag, kind)
}

/// [`to_vista_mcc`] by `table`.
pub fn to_vista_mcc_with(
    table: &Table,
    tag: &LooseTag,
    kind: VistaMccKind,
    raw: &mut dyn FnMut(&RawRes) -> Option<Vec<u8>>,
) -> Result<Converted> {
    if matches!(tag.body, Body::Alias { .. }) {
        return Ok(unchanged(tag));
    }
    refuse(table, tag, kind)?;
    let mut out = if tag.key.group == JMAD {
        vista_mcc_anim::to_vista_mcc(tag, raw)?
    } else {
        step(table, VistaMccKind::Vista, tag, Way::ToVistaMcc)?
    };
    if kind == VistaMccKind::Mcc {
        out = step(table, VistaMccKind::Mcc, &out, Way::ToVistaMcc)?;
    }
    Ok(Converted {
        tag: out,
        raws: Vec::new(),
    })
}

/// [`to_xbox`] by `table`.
pub fn to_xbox_with(table: &Table, tag: &LooseTag, kind: VistaMccKind) -> Result<Converted> {
    if matches!(tag.body, Body::Alias { .. }) {
        return Ok(unchanged(tag));
    }
    refuse(table, tag, kind)?;
    let mut out = tag.clone();
    if kind == VistaMccKind::Mcc {
        out = step(table, VistaMccKind::Mcc, &out, Way::ToXbox)?;
    }
    if tag.key.group == JMAD {
        let (tag, raws) = vista_mcc_anim::from_vista_mcc(&out)?;
        return Ok(Converted { tag, raws });
    }
    Ok(Converted {
        tag: step(table, VistaMccKind::Vista, &out, Way::ToXbox)?,
        raws: Vec::new(),
    })
}

fn unchanged(tag: &LooseTag) -> Converted {
    Converted {
        tag: tag.clone(),
        raws: Vec::new(),
    }
}

/// A group whose Vista/MCC layout is a `replace` entry (other than `jmad`) has
/// no conversion: the caller takes the tag from the target.
fn refuse(table: &Table, tag: &LooseTag, kind: VistaMccKind) -> Result<()> {
    let group = tag.key.group;
    if group == JMAD {
        return Ok(());
    }
    let hit = table
        .replaces
        .iter()
        .find(|r| r.group == group && (r.kind == VistaMccKind::Vista || kind == VistaMccKind::Mcc));
    match hit {
        Some(r) => Err(Error::Invalid(format!(
            "{}: the {} form of `{}` is not a conversion of the Xbox form; take the tag from the target",
            tag.key,
            kind_word(r.kind),
            hex_fourcc(group)
        ))),
        None => Ok(()),
    }
}

/// Which way a step goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Source layout to new layout ([`convert_element`]).
    ToVistaMcc,
    /// New layout back to the source layout ([`revert_element`]).
    ToXbox,
}

/// One side's edits (`side`) applied to, or undone from, `tag`.
fn step(table: &Table, side: VistaMccKind, tag: &LooseTag, way: Way) -> Result<LooseTag> {
    let group = tag.key.group;
    let mut edits: BTreeMap<&[u32], &Edit> = BTreeMap::new();
    for e in table
        .edits
        .iter()
        .filter(|e| e.kind == side && e.group == group)
    {
        if edits.insert(e.path.as_slice(), e).is_some() {
            return Err(Error::Invalid(format!(
                "two {} edits for {} {}",
                kind_word(side),
                hex_fourcc(group),
                path_text(&e.path)
            )));
        }
    }
    let Body::Tree(t) = &tag.body else {
        return Ok(tag.clone());
    };
    if edits.is_empty() {
        return Ok(tag.clone());
    }
    let tree = convert_tree(group, side, t, &edits, way)
        .map_err(|m| Error::Invalid(format!("{} ({} edits): {m}", tag.key, kind_word(side))))?;
    Ok(LooseTag {
        key: tag.key.clone(),
        body: Body::Tree(tree),
    })
}

fn convert_tree(
    group: FourCC,
    side: VistaMccKind,
    t: &Tree,
    edits: &BTreeMap<&[u32], &Edit>,
    way: Way,
) -> std::result::Result<Tree, String> {
    if t.nodes.is_empty() {
        return Err("the tree has no root".into());
    }
    let mut nodes = t.nodes.clone();
    // Each node's path at its first visit: a node the cache compiler shared
    // is converted once.
    let mut seen: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut stack: Vec<(u32, Vec<u32>)> = vec![(0, Vec::new())];
    while let Some((i, path)) = stack.pop() {
        if let Some(first) = seen.get(&i) {
            if *first != path && (governs(edits, first) || governs(edits, &path)) {
                return Err(format!(
                    "node {i} is reached at {} and at {}, and an edit lies at or below one of them",
                    path_text(first),
                    path_text(&path)
                ));
            }
            continue;
        }
        let old = t
            .nodes
            .get(i as usize)
            .ok_or_else(|| format!("node {i} of {}", t.nodes.len()))?;
        let (new, children) = match edits.get(path.as_slice()) {
            Some(e) => convert_node(group, side, &path, e, old, way)
                .map_err(|m| format!("{}: {m}", path_text(&path)))?,
            None => (old.clone(), children_of(old)),
        };
        for (offset, child) in children {
            let mut p = path.clone();
            p.push(offset);
            stack.push((child, p));
        }
        nodes[i as usize] = new;
        seen.insert(i, path);
    }
    let (nodes, raws) = compact(nodes, &t.raws)?;
    Ok(Tree {
        region: t.region,
        nodes,
        raws,
        losses: t.losses.clone(),
        format: t.format,
    })
}

/// Whether an edit lies at `path` or below it.
fn governs(edits: &BTreeMap<&[u32], &Edit>, path: &[u32]) -> bool {
    edits.keys().any(|k| k.starts_with(path))
}

/// The block children of a node no edit touches: (element offset, node).
fn children_of(n: &Node) -> Vec<(u32, u32)> {
    if n.size == 0 {
        return Vec::new();
    }
    n.fields
        .iter()
        .filter_map(|(o, v)| match v {
            Value::Block(c) => Some((o % n.size, *c)),
            _ => None,
        })
        .collect()
}

/// Bytes a field value occupies in its element.
fn width(v: &Value) -> u32 {
    match v {
        Value::Block(_) | Value::Data(_) => 8,
        Value::Ref(_) | Value::String(_) | Value::Raw(_) => 4,
        Value::Bsp => 12,
    }
}

/// Where a field of `width` bytes at `offset` lands going `way`: only when
/// one span holds all of it.
fn moved(e: &Edit, way: Way, offset: u32, width: u32) -> Option<u32> {
    match way {
        Way::ToVistaMcc => e.move_field(offset, width),
        Way::ToXbox => e
            .spans
            .iter()
            .find(|s| offset >= s.dst && offset + width <= s.dst + s.len)
            .map(|s| s.src + (offset - s.dst)),
    }
}

/// One node through `e`, and its surviving block children by their offset
/// in the source layout (the table's paths).
fn convert_node(
    group: FourCC,
    side: VistaMccKind,
    path: &[u32],
    e: &Edit,
    old: &Node,
    way: Way,
) -> std::result::Result<(Node, Vec<(u32, u32)>), String> {
    let (from, to) = match way {
        Way::ToVistaMcc => (e.from, e.to),
        Way::ToXbox => (e.to, e.from),
    };
    if old.size != from || from == 0 {
        return Err(format!(
            "elements of {:#x} bytes, the edit expects {from:#x}",
            old.size
        ));
    }
    if old.bytes.len() != old.count as usize * from as usize {
        return Err(format!(
            "{:#x} bytes for {} elements of {from:#x}",
            old.bytes.len(),
            old.count
        ));
    }
    let mut bytes = Vec::with_capacity(old.count as usize * to as usize);
    for el in old.bytes.chunks_exact(from as usize) {
        bytes.extend(match way {
            Way::ToVistaMcc => convert_element(e, el),
            Way::ToXbox => revert_element(e, el),
        });
    }
    let mut fields = Vec::with_capacity(old.fields.len());
    let mut children = Vec::new();
    for (off, v) in &old.fields {
        let (i, o) = (off / from, off % from);
        let Some(n) = moved(e, way, o, width(v)) else {
            continue;
        };
        if let Value::Block(c) = v {
            children.push((if way == Way::ToVistaMcc { o } else { n }, *c));
        }
        fields.push((i * to + n, v.clone()));
    }
    if way == Way::ToVistaMcc {
        for i in 0..old.count {
            let base = i * to;
            for (&o, f) in &e.fields {
                let at = (base + o) as usize;
                match f {
                    Field::TagRef if is_cursor(group, side, path, o) => {
                        bytes[at..at + 4].copy_from_slice(&MCSR.as_u32().to_le_bytes());
                        fields.push((base + o + 4, Value::Ref(TagKey::new(MCSR, WGIT_CURSOR))));
                    }
                    // Null: group and datum -1.
                    Field::TagRef => bytes[at..at + 8].fill(0xff),
                    Field::TagId | Field::Raw => bytes[at..at + 4].fill(0xff),
                    // Blocks and data empty, string IDs none, the rest zero.
                    _ => {}
                }
            }
        }
    }
    fields.sort_by_key(|f| f.0);
    Ok((
        Node {
            bytes,
            count: old.count,
            size: to,
            align: old.align,
            fields,
        },
        children,
    ))
}

/// The Vista `wgit` root's cursor reference.
fn is_cursor(group: FourCC, side: VistaMccKind, path: &[u32], offset: u32) -> bool {
    group == WGIT && side == VistaMccKind::Vista && path.is_empty() && offset == WGIT_CURSOR_AT
}

/// The nodes and raws reachable from node 0, in their old order (a tree
/// with nothing dropped comes back as it was).
pub(crate) fn compact(
    nodes: Vec<Node>,
    raws: &[RawRes],
) -> std::result::Result<(Vec<Node>, Vec<RawRes>), String> {
    let mut reached = vec![false; nodes.len()];
    let mut named = vec![false; raws.len()];
    let mut stack = vec![0u32];
    while let Some(i) = stack.pop() {
        let r = reached
            .get_mut(i as usize)
            .ok_or_else(|| format!("node {i} of {}", nodes.len()))?;
        if *r {
            continue;
        }
        *r = true;
        for (_, v) in &nodes[i as usize].fields {
            match v {
                Value::Block(c) | Value::Data(c) => stack.push(*c),
                Value::Raw(r) => {
                    *named
                        .get_mut(*r as usize)
                        .ok_or_else(|| format!("raw {r} of {}", raws.len()))? = true;
                }
                Value::Ref(_) | Value::String(_) | Value::Bsp => {}
            }
        }
    }
    let renumber = |keep: &[bool]| {
        let mut next = 0u32;
        keep.iter()
            .map(|&k| {
                k.then(|| {
                    next += 1;
                    next - 1
                })
            })
            .collect::<Vec<Option<u32>>>()
    };
    let node_at = renumber(&reached);
    let raw_at = renumber(&named);
    let mut out = Vec::with_capacity(nodes.len());
    for (i, mut n) in nodes.into_iter().enumerate() {
        if !reached[i] {
            continue;
        }
        for (_, v) in &mut n.fields {
            match v {
                Value::Block(c) | Value::Data(c) => *c = node_at[*c as usize].expect("reached"),
                Value::Raw(r) => *r = raw_at[*r as usize].expect("named"),
                Value::Ref(_) | Value::String(_) | Value::Bsp => {}
            }
        }
        out.push(n);
    }
    let raws = raws
        .iter()
        .zip(&named)
        .filter(|(_, k)| **k)
        .map(|(r, _)| r.clone())
        .collect();
    Ok((out, raws))
}
