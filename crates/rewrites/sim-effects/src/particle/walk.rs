//! The effect's location walk `0x178c80`, with the location filter
//! `0x17ae50`, the surface test and the node copy `0x175180`
//! (docs/rewrites/sim-effects/sim-effects.md, "Effect location walk and owner pairs").
//!
//! ```text
//! walk(effect, system, entry, a, b)                                  0x178c80
//!   effect node word +0x20 set:  system and its children take effect +0x1c/+0x20   0x175180
//!   cursor = system.+0x30                      (its first location)
//!   for each effect location of the entry's slot (+8) the filter accepts:   0x17ae50
//!     entry +0xe   0: tick            1: tick when not below the surface
//!                  2: tick when below  3: skip
//!     tick = system_tick(a, b, cursor, place, always = the location's flag)   0x175270
//! ```
//!
//! The filter's mode is the entry's word `+0x12`: 1 takes the flagged
//! locations (node word not `0xffff` with bit 15 set), 3 takes every one,
//! any other the unflagged. The surface test reads the world record
//! `[0x4e0348]`: the effect's node (`+0x20`) selects a `0xb0`-byte record
//! whose byte `+0x70` names a `0x18`-byte plane (`+0x68`; bit 7 set to use
//! it): below is `dot(normal, position) - d < 0`.
//!
//! The place record `0x178bc0` is [`place_record`] (the caller builds each
//! location's place with it), and the system's colour `0x175a80` is
//! [`super::colour`], applied after the node copy when the walk is given the
//! tag interface's answers ([`Walk::tint`]).

use sim_world::Handle;

use super::clock::{self, Lod, Tick};
use super::colour::{self, Tint};
use super::emitter::{Ctx, PlaceRecord};
use super::place::compose;
use super::records::NONE;
use super::shape::Retail;
use super::table::ParticleTable;
use super::update::{addss, mulss, subss};

/// `[0x4e0348]`: the world record the surface test reads.
pub const WORLD: u32 = 0x004e_0348;

/// One effect location (`0x3c` bytes in `[0x4ea938]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectLoc {
    /// The record's `+2` word: the node, `0xffff` for none.
    pub node: u16,
    /// `+0x30`: the point the surface test measures.
    pub position: [f32; 3],
    /// The place `0x178bc0` makes of it.
    pub place: PlaceRecord,
}

/// Whether a location is flagged for the filter: a node and bit 15.
pub fn flagged(node: u16) -> bool {
    node != 0xffff && node & 0x8000 != 0
}

/// `0x17ae50`'s accept: mode 1 the flagged, mode 3 every location, else the
/// unflagged.
pub fn accepts(mode: i16, flagged: bool) -> bool {
    match mode {
        1 => flagged,
        3 => true,
        _ => !flagged,
    }
}

/// The surface test (`0x178d3b`/`0x178db7`'s `dl`): whether `point` is below
/// the plane the effect's `node` selects. No node, no plane, an invalid one
/// or one with bit 7 clear is not below.
pub fn below_surface(r: &dyn Retail, world: u32, node: u16, point: [f32; 3]) -> bool {
    if node == 0xffff {
        return false;
    }
    let nodes = r.word(world.wrapping_add(0xa0));
    let record = nodes.wrapping_add((i32::from(node as i16) as u32).wrapping_mul(0xb0));
    let plane = r.byte(record.wrapping_add(0x70));
    if plane == 0xff {
        return false;
    }
    let planes = r.word(world.wrapping_add(0x68));
    let at = planes.wrapping_add(u32::from(plane & 0x7f).wrapping_mul(0x18));
    if r.half(at.wrapping_add(2)) == 0xffff || plane & 0x80 == 0 {
        return false;
    }
    let f = |off: u32| f32::from_bits(r.word(at.wrapping_add(off)));
    let dot = addss(addss(mulss(f(0xc), point[2]), mulss(f(8), point[1])), mulss(f(4), point[0]));
    // `comiss 0, x`, `jbe`: below only for an ordered x under zero.
    0.0 > subss(dot, f(0x10))
}

/// What `0x178bc0` reads of the effect datum: the object it rides on
/// (`+0x48`) and that object's node matrices (`+0x116`, `0x34` bytes each),
/// as scale, three axes and the point.
#[derive(Clone, Copy, Debug)]
pub struct Mounted<'a> {
    /// The object word; [`NONE`] for none.
    pub object: u32,
    /// The object's node table.
    pub nodes: &'a [PlaceRecord],
}

fn words(p: &PlaceRecord) -> [f32; 13] {
    let m = p.matrix;
    [p.scale, m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], p.position[0], p.position[1], p.position[2]]
}

fn record(w: [f32; 13]) -> PlaceRecord {
    PlaceRecord { scale: w[0], matrix: [w[1], w[2], w[3], w[4], w[5], w[6], w[7], w[8], w[9]], position: [w[10], w[11], w[12]] }
}

/// `0x178bc0(esi = effect, ebx = location)`: the place a location emits
/// from. A location with no node (`0xffff`), or an effect with no object,
/// keeps its own `local` place (the record at `+8`). Else the location's
/// node matrix of the object (`0x17af30`, which is `0x17aec0`'s table copy
/// at `node & 0x7fff`) takes the location's place after it (`0x142a60`).
///
/// A flagged node of an effect with a view-model (`+0x58`) reads the local
/// player's hand matrices (`0x1664a5`, `0x1664da`), and the visible-cluster
/// shift `0x3eb20` / `0x3ebd0` moves the result into the view: both are the
/// live game's views, which playback has not, so they are logged gaps and
/// the object's own node and the unshifted place are taken.
pub fn place_record(node: u16, local: &PlaceRecord, on: &Mounted<'_>) -> PlaceRecord {
    if node == 0xffff || on.object == NONE {
        return *local;
    }
    let index = usize::from(node & 0x7fff);
    let Some(base) = on.nodes.get(index) else {
        return logging::gap!(*local, "effect place record: node {index} is past the object's {} node matrices (0x178bc0)", on.nodes.len());
    };
    if node & 0x8000 != 0 {
        logging::gap!((), "effect place record: a flagged node reads the view-model's hand matrices (0x1664a5, 0x1664da), which playback has not; the object's node matrix is taken (0x178bc0)");
    }
    logging::gap!((), "effect place record: the view's cluster shift (0x3eb20, 0x3ebd0) is not applied (0x178bc0)");
    record(compose(&words(base), &words(local)))
}

/// `0x175180`: the system and each of its descendants take the effect's two
/// node words (`+0x1c`, `+0x20`).
pub fn copy_node(table: &mut ParticleTable, system: Handle, words: [u32; 2]) {
    let Some(s) = table.systems.get_mut(system) else { return };
    s.set_word(0x1c, words[0]);
    s.set_word(0x20, words[1]);
    let mut child = s.word(0x40);
    while child != NONE {
        let Some(h) = table.systems.at_chain(child) else { return };
        copy_node(table, h, words);
        child = table.systems.get(h).map_or(NONE, |s| s.word(0x38));
    }
}

/// One call of `0x178c80`.
pub struct Walk<'a> {
    pub system: Handle,
    /// The system's entry.
    pub entry: u32,
    /// The effect time before the step and the step: `0x175270`'s record.
    pub a: f32,
    pub b: f32,
    /// Seconds a tick, for the emitter step.
    pub dt: f32,
    /// The effect's `+0x1c` and `+0x20` words; `None` when its node (`+0x20`
    /// low half) is `0xffff`.
    pub node: Option<[u32; 2]>,
    /// The effect locations of the entry's slot, in chain order.
    pub locations: &'a [EffectLoc],
    /// The particle tag interface's two answers and the effect's colours
    /// (`0x175a80`); `None` when the caller has none, which keeps the
    /// system's colour.
    pub tint: Option<Tint>,
}

/// `0x178c80`: one system's tick over the effect's locations. Returns the
/// number of locations ticked.
pub fn run(c: &mut Ctx<'_>, w: &Walk<'_>, lod: &Lod) -> usize {
    let r = c.r;
    if let Some(words) = w.node {
        copy_node(c.table, w.system, words);
    }
    if let Some(colour) = w.tint.as_ref().and_then(|t| colour::system_colour(r, t)) {
        if let Some(s) = c.table.systems.get_mut(w.system) {
            s.set_colour(colour);
        }
    }
    let mode = r.half(w.entry.wrapping_add(0x12)) as i16;
    let surface = r.half(w.entry.wrapping_add(0xe)) as i16;
    let world = r.word(WORLD);
    let node = w.node.map_or(0xffff, |n| n[1] as u16);
    // Playback has no marker locations: a mode-1 system with none flagged
    // takes every location, each as flagged.
    let force = mode == 1
        && !w.locations.iter().any(|l| flagged(l.node))
        && logging::gap!(true, "effect marker locations: the filter 0x17ae50 mode 1 finds none flagged, so every location is taken (0x178c80)");
    let mut cursor = c.table.systems.get(w.system).map_or(NONE, |s| s.word(0x30));
    let mut ticked = 0;
    for loc in w.locations {
        let on = flagged(loc.node) || force;
        if !(force || accepts(mode, flagged(loc.node))) {
            continue;
        }
        let go = match surface {
            0 => true,
            1 => !below_surface(r, world, node, loc.position),
            2 => below_surface(r, world, node, loc.position),
            3 => false,
            n => logging::gap!(false, "effect location walk: surface mode {n} is past the jump table at 0x178e98 (0x178c80)"),
        };
        if !go {
            continue;
        }
        let k = Tick { system: w.system, entry: w.entry, a: w.a, b: w.b, cursor, place: loc.place, dt: w.dt };
        let lod = Lod { always: on, ..lod.clone() };
        cursor = clock::system_tick(c, &k, &lod);
        ticked += 1;
    }
    ticked
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Mem(BTreeMap<u32, u8>);

    impl Retail for Mem {
        fn byte(&self, at: u32) -> u8 {
            self.0.get(&at).copied().unwrap_or(0)
        }
    }

    fn put(m: &mut Mem, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            m.0.insert(at + i as u32, b);
        }
    }

    /// A world with node 1's record naming plane 2: the plane `z = 5`.
    fn world(bit7: bool) -> Mem {
        let mut m = Mem(BTreeMap::new());
        put(&mut m, 0x100 + 0xa0, 0x1000);
        put(&mut m, 0x100 + 0x68, 0x2000);
        m.0.insert(0x1000 + 0xb0 + 0x70, 2 | if bit7 { 0x80 } else { 0 });
        let plane = 0x2000 + 2 * 0x18;
        put(&mut m, plane + 0xc, 1.0f32.to_bits());
        put(&mut m, plane + 0x10, 5.0f32.to_bits());
        m
    }

    #[test]
    fn the_filter_modes() {
        assert!(accepts(1, true) && !accepts(1, false));
        assert!(accepts(3, true) && accepts(3, false));
        assert!(!accepts(0, true) && accepts(0, false) && accepts(2, false) && !accepts(-1, true));
        assert!(!flagged(0xffff) && flagged(0x8001) && !flagged(0x0001));
    }

    #[test]
    fn below_is_under_the_plane_only_with_bit_7() {
        let m = world(true);
        assert!(below_surface(&m, 0x100, 1, [0.0, 0.0, 4.0]));
        assert!(!below_surface(&m, 0x100, 1, [0.0, 0.0, 6.0]));
        assert!(!below_surface(&m, 0x100, 1, [0.0, 0.0, 5.0]));
        assert!(!below_surface(&m, 0x100, 0xffff, [0.0, 0.0, 4.0]));
        assert!(!below_surface(&world(false), 0x100, 1, [0.0, 0.0, 4.0]));
    }

    #[test]
    fn a_plane_index_of_ff_or_an_invalid_plane_is_not_below() {
        let mut m = world(true);
        m.0.insert(0x1000 + 0xb0 + 0x70, 0xff);
        assert!(!below_surface(&m, 0x100, 1, [0.0, 0.0, 4.0]));
        let mut m = world(true);
        m.0.insert(0x2000 + 2 * 0x18 + 2, 0xff);
        m.0.insert(0x2000 + 2 * 0x18 + 3, 0xff);
        assert!(!below_surface(&m, 0x100, 1, [0.0, 0.0, 4.0]));
    }
}
