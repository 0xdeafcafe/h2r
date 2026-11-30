//! The effect's marker locations: what `0x178360` makes of an effect tag's
//! names at an effect's start, read from the map's tags in the game process
//! (docs/game/theater.md, "Playing the state track").
//!
//! Each name of the effect tag's `locations` block (`+0xc` count, `+0x10`
//! names; docs/formats/effects.md) becomes the markers of that name on the
//! object's model, one location a marker: on the marker's node, with the
//! marker's own frame, flagged as a location the model answered — the bit
//! `0x1785c0` takes from `0x178360`'s found mask, which the location walk's
//! mode 1 selects (`sim_effects::particle::walk`).
//!
//! The model is the object's, found as `0xb8d30` finds it: the definition
//! tag's model reference (`hlmt` at the definition's `+0x38`,
//! docs/formats/objects.md), the model's render model (`mode` at its `+0x4`)
//! and the render model's `marker_groups` block (`+0x58`): records of `0xc`,
//! a group's name with its block of `0x24` markers — the node byte at `+2`,
//! the translation at `+4`, the rotation at `+0x10`
//! (crates/formats/tags/src/defs/mode.txt). `0x1d8f50` walks that block at
//! tag level, and its record is the location: the node word, scale 1, the
//! rotation's matrix (`0x141e10`) and the translation.
//!
//! What this does not answer is named: `"replace"` (`0x070054e`) names the
//! effect's own start marker — the word `0x178360` takes from the effect
//! instance, which a film does not record — and a variant's region and
//! permutation filter (`0x1d8f50` applies one only when the render model is
//! posed for it), so every marker of a name is taken.

use sim_effects::particle::emitter::PlaceRecord;
use sim_effects::particle::stepper::StartLocation;

use super::effect_defs::Tags;

/// The effect tag's `locations` block: the name count at `+0xc` and the
/// names, one string ID each, at `+0x10` (docs/formats/effects.md).
const COUNT: u32 = 0x0c;
const NAMES: u32 = 0x10;
/// The object definition's model reference: the `hlmt` datum at `+0x38`
/// (docs/formats/objects.md, the shared `obje` header).
const MODEL: u32 = 0x38;
/// The model's render-model reference: the `mode` datum at `+0x4`
/// (docs/formats/objects.md, `hlmt`).
const RENDER_MODEL: u32 = 0x04;
/// The render model's `marker_groups` block: the group count at `+0x58` and
/// the records at `+0x5c`, `0xc` each — the group's name at `+0`, its
/// marker count at `+4` and its markers at `+8`.
const GROUPS: u32 = 0x58;
const GROUP_STRIDE: u32 = 0x0c;
/// One marker: the node byte at `+2`, the translation at `+4` and the
/// rotation (x, y, z, w) at `+0x10` (crates/formats/tags/src/defs/mode.txt).
const MARKER_STRIDE: u32 = 0x24;

/// The node word's flag bit: a location the model answered, which the
/// location walk's mode 1 takes (`0x1785c0`'s flag argument).
const FLAGGED: u16 = 0x8000;

/// `"replace"` (`0x070054e`): the location that takes the effect's own start
/// marker, the word `0x178360` swaps in from the effect instance.
const REPLACE: u32 = 0x0700_054e;
/// `"root"` (`0x040054f`): the name that makes one location on the first
/// node when the model holds no marker of it (`0x1784d5`).
const ROOT: u32 = 0x0400_054f;
/// The most markers one name makes: `0x178360`'s sixteen-record buffer.
const MAX_PER_NAME: u32 = 0x10;
/// The most names read: the effect's `LOCATION_SLOTS` chain heads
/// (`sim_effects::table::Effect`); a name past them has no chain to fill.
/// A corrupt count is bounded the same way, as the guest's own walk is not.
const MAX_NAMES: u32 = 32;
/// The most groups scanned for a name; a corrupt count is bounded the same
/// way, as the guest's own walk is not.
const MAX_GROUPS: u32 = 0x1000;

/// The effect's locations on the object whose definition tag is
/// `object_tag`, `EffectDefs::locations`' answer: for each name of the
/// effect tag's `locations` block, the render model's markers of that name,
/// in block order, each flagged onto its node with its own frame. A name the
/// model does not answer makes no location — the start's own records are
/// `0x178360`'s answer for it, which playback holds as the start's place —
/// except `"root"`, which takes the first node unflagged. `None` when the
/// effect tag is not in the table.
pub fn locations(r: &Tags<'_>, effect: u32, object_tag: u32) -> Option<Vec<StartLocation>> {
    let data = r.data(effect)?;
    let names = r.word(data.wrapping_add(NAMES));
    let definition = r.data(object_tag);
    let groups = definition.and_then(|definition| marker_groups(r, definition));
    let mut out = Vec::new();
    for i in 0..r.word(data.wrapping_add(COUNT)).min(MAX_NAMES) {
        let name = r.word(names.wrapping_add(4 * i));
        if name == 0 {
            continue;
        }
        if name == REPLACE {
            // The instance's own marker, which a film does not record: the
            // name makes no location, so the start keeps its own place.
            logging::gap!((), "theater markers: the location name \"replace\" ({REPLACE:#x}) takes the effect's own start marker, which the film does not record, so the name makes no location (0x178360)");
            continue;
        }
        // The markers the model answers, to the buffer's sixteen; a name it
        // answers with none makes no location — the start's own records are
        // 0x178360's answer for it — except "root", which takes the first
        // node unflagged (`0x1784d5`).
        let mut made = 0;
        if let Some((count, array)) = groups.and_then(|groups| find_group(r, groups, name)) {
            for m in 0..count.min(MAX_PER_NAME) {
                out.push(marker(r, array.wrapping_add(MARKER_STRIDE * m)));
                made += 1;
            }
        }
        if made == 0 && name == ROOT && definition.is_some() {
            out.push(StartLocation { node: 0, local: PlaceRecord::at([0.0, 0.0, 0.0]) });
        }
    }
    Some(out)
}

/// The render model's `marker_groups` block of the object's definition tag:
/// its group count and records. `None` when the definition, its model
/// (`hlmt` at the definition's `+0x38`) or the model's render model (`mode`
/// at its `+0x4`) is not in the table — the references `0xb8d30` walks.
fn marker_groups(r: &Tags<'_>, definition: u32) -> Option<(u32, u32)> {
    let model = r.data(r.word(definition.wrapping_add(MODEL))?)?;
    let render = r.data(r.word(model.wrapping_add(RENDER_MODEL))?)?;
    Some((r.word(render.wrapping_add(GROUPS)), r.word(render.wrapping_add(GROUPS + 4))))
}

/// The markers block of the group named `name`: `0x1d8f00`'s answer, the
/// first group whose name is the string ID `name`. `None` when no group of
/// the block carries the name.
fn find_group(r: &Tags<'_>, (count, array): (u32, u32), name: u32) -> Option<(u32, u32)> {
    (0..count.min(MAX_GROUPS))
        .find(|&g| r.word(array.wrapping_add(GROUP_STRIDE * g)) == name)
        .map(|g| {
            let group = array.wrapping_add(GROUP_STRIDE * g);
            (r.word(group.wrapping_add(4)), r.word(group.wrapping_add(8)))
        })
}

/// One marker as a location: on its node and flagged, with the frame
/// `0x1d8f50` writes — scale 1, the rotation's matrix and the translation.
fn marker(r: &Tags<'_>, at: u32) -> StartLocation {
    let rotation = [
        f32::from_bits(r.word(at.wrapping_add(0x10))),
        f32::from_bits(r.word(at.wrapping_add(0x14))),
        f32::from_bits(r.word(at.wrapping_add(0x18))),
        f32::from_bits(r.word(at.wrapping_add(0x1c))),
    ];
    let position = [
        f32::from_bits(r.word(at.wrapping_add(0x4))),
        f32::from_bits(r.word(at.wrapping_add(0x8))),
        f32::from_bits(r.word(at.wrapping_add(0xc))),
    ];
    StartLocation {
        node: FLAGGED | u16::from(r.byte(at.wrapping_add(2))),
        local: PlaceRecord { scale: 1.0, matrix: basis(&rotation), position },
    }
}

/// The rotation's basis, `0x141e10` term for term: the row-major matrix of
/// the quaternion (x, y, z, w), scaled by `2/norm`. A quaternion whose norm
/// is not above `1e-4` (`[0x45dbdc]`, `0x141e10`'s compare) keeps the
/// identity — the scale is not taken. Each product groups as `0x141e10`
/// groups it, the scale on one factor alone (`x·(y·s)`, not `(x·y)·s`), so
/// the bits match retail's.
fn basis(q: &[f32; 4]) -> [f32; 9] {
    let [x, y, z, w] = *q;
    let norm = x * x + y * y + z * z + w * w;
    let s = if norm > 1e-4 { 2.0 / norm } else { 0.0 };
    let (sx, sy, sz) = (x * s, y * s, z * s);
    let (xx, yy, zz) = (x * sx, y * sy, z * sz);
    let (xy, xz, yz) = (x * sy, x * sz, y * sz);
    let (xw, yw, zw) = (sx * w, sy * w, sz * w);
    [
        1.0 - (zz + yy), xy + zw, xz - yw, //
        xy - zw, 1.0 - (zz + xx), yz + xw, //
        xz + yw, yz - xw, 1.0 - (yy + xx),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theater::effect_defs::{Interfaces, MapEffects};
    use guest_layout::memory::GuestMemory;
    use sim_effects::particle::records::Particle;
    use sim_effects::particle::stepper::Interface;
    use std::collections::BTreeMap;
    use theater_state::particles::{EffectDefs, Looks};

    /// The tag table's pointer (`[0x4e3b44]`).
    const TAGS: u32 = 0x004e_3b44;

    /// Memory as sparse words, as `effect_defs`' tests hold it.
    #[derive(Default)]
    struct Words(BTreeMap<u32, u32>);

    impl Words {
        fn put(&mut self, at: u32, v: u32) {
            self.0.insert(at & !3, v);
        }
        fn bytes(&mut self, at: u32, v: &[u8]) {
            for (i, b) in v.iter().enumerate() {
                let a = at + i as u32;
                let w = self.0.entry(a & !3).or_insert(0);
                let shift = 8 * (a & 3);
                *w = (*w & !(0xff << shift)) | u32::from(*b) << shift;
            }
        }
        fn f32(&mut self, at: u32, v: f32) {
            self.put(at, v.to_bits());
        }
    }

    impl GuestMemory for Words {
        fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
            for (i, b) in buf.iter_mut().enumerate() {
                let a = addr + i as u32;
                let w = self.0.get(&(a & !3)).copied().unwrap_or(0);
                *b = (w >> (8 * (a & 3))) as u8;
            }
            Ok(())
        }
        fn write(&mut self, _: u32, _: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
            Ok(())
        }
    }

    /// No interface answers, as `effect_defs`' tests hold it.
    struct None_;

    impl Interfaces for None_ {
        fn interface(&self, _: u32) -> Option<Interface> {
            None
        }
        fn rest_query(&self, _: &Particle) -> bool {
            false
        }
        fn looks(&self, _: u32) -> Option<Looks> {
            None
        }
    }

    /// The string IDs the tags name their markers with.
    const MUZZLE: u32 = 0x0600_0042;
    const UNUSED: u32 = 0x0700_0043;

    /// Tag 1: an effect of two location names. Tag 2: an object definition
    /// whose model is tag 3, whose render model is tag 4, whose first marker
    /// group holds two markers.
    fn memory() -> Words {
        let mut m = Words::default();
        let (table, effe, names, obje, hlmt, mode, groups, markers) =
            (0x1000, 0x2000, 0x2800, 0x3000, 0x3800, 0x4000, 0x4800, 0x5000);
        m.put(TAGS, table);
        for (tag, data) in [(1, effe), (2, obje), (3, hlmt), (4, mode)] {
            m.put(table + 0x10 * tag + 8, data);
        }
        m.put(effe + COUNT, 2);
        m.put(effe + NAMES, names);
        m.put(names, MUZZLE);
        m.put(names + 4, ROOT);
        m.put(obje + MODEL, 0x0100_0003);
        m.put(hlmt + RENDER_MODEL, 0x0200_0004);
        m.put(mode + GROUPS, 2);
        m.put(mode + GROUPS + 4, groups);
        m.put(groups, MUZZLE);
        m.put(groups + 4, 2);
        m.put(groups + 8, markers);
        m.put(groups + GROUP_STRIDE, UNUSED);
        // The first marker: node 3, translated, unrotated.
        m.bytes(markers + 2, &[3]);
        for (i, v) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            m.f32(markers + 0x4 + 4 * i, v);
        }
        m.f32(markers + 0x1c, 1.0);
        // The second: node 5, at the origin, turned a third of a turn about
        // the diagonal (x = y = z = w = 0.5).
        let at = markers + MARKER_STRIDE;
        m.bytes(at + 2, &[5]);
        for i in 0..4 {
            m.f32(at + 0x10 + 4 * i, 0.5);
        }
        m
    }

    fn defs(m: &Words) -> MapEffects<'_, None_> {
        MapEffects::new(m, None_)
    }

    #[test]
    fn a_names_markers_become_flagged_locations_on_their_nodes() {
        let m = memory();
        let d = defs(&m);
        let locations = d.locations(1, 2).expect("the effect tag is in the table");
        assert_eq!(locations.len(), 2);
        assert_eq!(locations[0].node, 0x8000 | 3);
        assert_eq!(locations[0].local.scale, 1.0);
        assert_eq!(locations[0].local.matrix, PlaceRecord::IDENTITY);
        assert_eq!(locations[0].local.position, [1.0, 2.0, 3.0]);
        assert_eq!(locations[1].node, 0x8000 | 5);
        // The third of a turn about the diagonal cycles the axes: 0x141e10's
        // terms of (0.5, 0.5, 0.5, 0.5), whose norm is 1 and so scale 2.
        assert_eq!(locations[1].local.matrix, [0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(locations[1].local.position, [0.0; 3]);
    }

    #[test]
    fn root_without_markers_takes_the_first_node_unflagged() {
        let mut m = memory();
        // The effect's only name is "root", which no group carries.
        let names = m.0[&(0x2000 + NAMES)];
        m.put(names, ROOT);
        let d = defs(&m);
        let locations = d.locations(1, 2).unwrap();
        assert_eq!(locations, vec![StartLocation { node: 0, local: PlaceRecord::at([0.0, 0.0, 0.0]) }]);
    }

    #[test]
    fn a_name_the_model_answers_with_no_markers_makes_no_location() {
        let mut m = memory();
        let names = m.0[&(0x2000 + NAMES)];
        m.put(names, UNUSED);
        // The second group carries "root" with no markers: the fallback
        // takes the first node all the same, as the not-found name does.
        m.put(0x4800 + GROUP_STRIDE, ROOT);
        let d = defs(&m);
        assert_eq!(d.locations(1, 2).unwrap().len(), 1);
    }

    #[test]
    fn no_render_model_answers_nothing_but_root() {
        let mut m = memory();
        m.put(0x3800 + RENDER_MODEL, 0xffff_ffff);
        let d = defs(&m);
        assert_eq!(d.locations(1, 2).unwrap().len(), 1);
    }

    #[test]
    fn an_object_not_in_the_table_makes_no_location() {
        let m = memory();
        let d = defs(&m);
        // Not even "root": with no object there is no marker to fall back
        // from (0x178360's own records path).
        assert_eq!(d.locations(1, 9), Some(Vec::new()));
    }

    #[test]
    fn an_effect_not_in_the_table_is_not_answered() {
        let m = memory();
        let d = defs(&m);
        assert_eq!(d.locations(9, 2), None);
    }

    #[test]
    fn the_marker_cap_of_one_name_is_the_buffers() {
        let mut m = memory();
        m.put(0x4800 + 4, 0x20);
        let d = defs(&m);
        assert_eq!(d.locations(1, 2).unwrap().len(), 0x10 + 1);
    }
}
