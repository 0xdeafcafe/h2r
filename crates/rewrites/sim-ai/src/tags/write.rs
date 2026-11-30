//! The inverse of [`AiTags::load`]: [`AiTags::write_guest`] puts the views into guest memory as the
//! tag data `load` reads them from, so a lifted function run over that memory (the differential
//! harness, `tests/differential/oracle.rs`) sees the tags a fixture seeds.
//!
//! The memory above the heap is zero (the harness resizes the image's RAM with zeros), so a block
//! is written by its non-zero bytes only. A view that is not loaded (`None`) is not written: the
//! guest's pointer to it stays null, as before a map is loaded.
//!
//! What the views drop, the writer fills in:
//! - The salt of a tag's datum: a fixture's `with_*` call records it (`AiTags::datums`), and
//!   [`AiTags::load`] reads it from the index. A slot with none gets `0xe0ff_0000 | slot`.
//! - The group of a definition: a slot with a character is `char`, a style `styl`, a vehicle `vehi`,
//!   a slot with unit words `bipd`, with a projectile limit `proj`, any other with a definition word
//!   `weap`. One slot is one group (the first of that order); a fixture that puts two kinds of data
//!   in one slot gets the first kind's.
//! - A vehicle's `+0x1ec` is both its definition flags and the unit words' `d1ec`: the vehicle's
//!   flags are written.
//! - A character's `0x34`, `0x64`, `0xcc` and `0xdc` blocks come from the raw blocks of
//!   `Lane2Tags` when they have elements, else from the `CharacterTag`'s parsed fields.

use guest_layout::points::{TAG_ENTRIES, TAG_INDEX};
use guest_layout::{Fault as MemFault, MemMut};

use super::*;
use crate::tags_l2::{CHAR_BLOCKS, RawBlock};

/// Where the scenario, the structure bsp and the globals tag are (`load_guest`'s three words).
const SCENARIO_AT: u32 = 0x004e_0350;
const BSP_AT: u32 = 0x004e_0348;
const GLOBALS_AT: u32 = 0x004e_034c;

struct Out<'a, M: MemMut + ?Sized> {
    m: &'a mut M,
    heap: &'a mut u32,
}

impl<M: MemMut + ?Sized> Out<'_, M> {
    fn alloc(&mut self, len: usize) -> u32 {
        let at = (*self.heap).next_multiple_of(16);
        *self.heap = at + (len as u32).max(1);
        at
    }

    fn put(&mut self, at: u32, bytes: &[u8]) -> Result<(), MemFault> {
        self.m.write_bytes(at, bytes)
    }

    fn put32(&mut self, at: u32, v: u32) -> Result<(), MemFault> {
        self.put(at, &v.to_le_bytes())
    }

    /// A new block holding `bytes`; its address.
    fn block(&mut self, bytes: &[u8]) -> Result<u32, MemFault> {
        let at = self.alloc(bytes.len());
        self.put(at, bytes)?;
        Ok(at)
    }

    /// The pair a block's count and address make, at `at`: the address 0 for no elements.
    fn set_block(&mut self, at: u32, count: usize, data: &[u8]) -> Result<(), MemFault> {
        let addr = if count == 0 || data.is_empty() { 0 } else { self.block(data)? };
        self.put32(at, count as u32)?;
        self.put32(at + 4, addr)
    }
}

fn w8(b: &mut [u8], at: usize, v: u8) {
    b[at] = v;
}

fn w16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn w32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn wf(b: &mut [u8], at: usize, v: f32) {
    w32(b, at, v.to_bits());
}

/// `count` elements of `stride` bytes, each filled by `fill`.
fn elements<T>(items: &[T], stride: usize, fill: impl Fn(&mut [u8], &T)) -> Vec<u8> {
    let mut out = vec![0u8; items.len() * stride];
    for (chunk, item) in out.chunks_exact_mut(stride).zip(items) {
        fill(chunk, item);
    }
    out
}

impl AiTags {
    /// The datum of the tag in `slot`: the one recorded, else a made one.
    fn datum_of(&self, slot: u16) -> u32 {
        self.datums.get(&slot).copied().unwrap_or(0xe0ff_0000 | u32::from(slot))
    }

    /// The group of the tag in `slot` and whether it is a loaded tag at all (see the module doc).
    fn group_of(&self, slot: u16) -> Option<[u8; 4]> {
        if self.characters.contains_key(&slot) || self.l2.chars.contains_key(&slot) {
            Some(*b"char")
        } else if self.styles.contains_key(&slot) {
            Some(*b"styl")
        } else if self.vehicles.contains_key(&slot) {
            Some(*b"vehi")
        } else if self.unit_words.contains_key(&slot) || self.f238.contains_key(&slot) || self.dynamic_flags.contains_key(&slot) {
            Some(*b"bipd")
        } else if self.limit_e6.contains_key(&slot) {
            Some(*b"proj")
        } else if self.flags_bc.contains_key(&slot) || self.f_d0.contains_key(&slot) {
            Some(*b"weap")
        } else {
            None
        }
    }

    /// A character's tag data: `0x100` bytes of head and its blocks after.
    fn write_char<M: MemMut + ?Sized>(&self, o: &mut Out<'_, M>, slot: u16) -> Result<Vec<u8>, MemFault> {
        let mut head = vec![0u8; 0x100];
        let parsed = self.characters.get(&slot);
        let raw = self.l2.chars.get(&slot);
        let parent = parsed.map(|c| c.parent).or_else(|| raw.map(|r| r.parent)).unwrap_or(u32::MAX);
        w32(&mut head, 8, parent);
        for &(off, stride) in CHAR_BLOCKS {
            let off = off as usize;
            let from_raw = raw.and_then(|r| r.blocks.get(&(off as u32))).filter(|b| b.count > 0);
            let synth: Option<RawBlock> = match (off, parsed) {
                (0x34, Some(c)) if c.general_flags.is_some() || c.general_f8.is_some() => Some(RawBlock {
                    count: 1,
                    stride: 0xc,
                    data: elements(&[(c.general_flags.unwrap_or(0), c.general_f8.unwrap_or(0.0))], 0xc, |b, (f, f8)| {
                        w32(b, 0, *f);
                        wf(b, 8, *f8);
                    }),
                }),
                (0x64, Some(c)) if !c.swarm.is_empty() => Some(RawBlock {
                    count: c.swarm.len() as i32,
                    stride: 0x28,
                    data: elements(&c.swarm, 0x28, |b, s| {
                        for (at, v) in [(0x0, s.f00), (0x4, s.f04), (0xc, s.f0c), (0x10, s.f10), (0x14, s.f14), (0x18, s.f18), (0x1c, s.f1c), (0x20, s.f20), (0x24, s.f24)] {
                            wf(b, at, v);
                        }
                    }),
                }),
                (0xcc, Some(c)) if !c.weapons.is_empty() => Some(RawBlock {
                    count: c.weapons.len() as i32,
                    stride: 0xcc,
                    data: elements(&c.weapons, 0xcc, |b, (key, w)| {
                        w32(b, 0x8, *key);
                        w8(b, 0x0, w.flags);
                        for (at, v) in [(0xc, w.f0c), (0x14, w.f14), (0x18, w.f18), (0x24, w.f24), (0x28, w.f28), (0x2c, w.f2c), (0x30, w.f30), (0x58, w.f58), (0x5c, w.f5c), (0x8c, w.f8c), (0x90, w.f90)] {
                            wf(b, at, v);
                        }
                        w16(b, 0x94, w.s94 as u16);
                        w16(b, 0x96, w.s96 as u16);
                        for (i, v) in w.v60.iter().enumerate() {
                            wf(b, 0x60 + 4 * i, *v);
                        }
                    }),
                }),
                (0xdc, Some(c)) if !c.grenades.is_empty() => Some(RawBlock {
                    count: c.grenades.len() as i32,
                    stride: 0x3c,
                    data: elements(&c.grenades, 0x3c, |b, (key, g)| {
                        w16(b, 0x4, *key as u16);
                        w16(b, 0x34, g.s34 as u16);
                        w16(b, 0x36, g.s36 as u16);
                        wf(b, 0x38, g.f38);
                    }),
                }),
                _ => None,
            };
            let block = from_raw.cloned().or(synth);
            let Some(block) = block else {
                // A raw block with a count but no elements (the reader's bound): the count only.
                if let Some(b) = raw.and_then(|r| r.blocks.get(&(off as u32))) {
                    w32(&mut head, off, b.count as u32);
                }
                continue;
            };
            debug_assert_eq!(block.stride as usize, stride as usize);
            let addr = if block.data.is_empty() { 0 } else { o.block(&block.data)? };
            w32(&mut head, off, block.count as u32);
            w32(&mut head, off + 4, addr);
        }
        Ok(head)
    }

    /// A definition's tag data (`0x300` bytes): the words the views hold at their offsets.
    fn write_definition<M: MemMut + ?Sized>(&self, o: &mut Out<'_, M>, slot: u16) -> Result<Vec<u8>, MemFault> {
        let mut b = vec![0u8; 0x300];
        if let Some(v) = self.flags_bc.get(&slot) {
            w32(&mut b, 0xbc, *v);
        }
        if let Some(v) = self.f_d0.get(&slot) {
            wf(&mut b, 0xd0, *v);
        }
        if let Some(v) = self.f238.get(&slot) {
            wf(&mut b, 0x238, *v);
        }
        if let Some(v) = self.limit_e6.get(&slot) {
            w16(&mut b, 0xe6, *v as u16);
        }
        if let Some(w) = self.unit_words.get(&slot) {
            wf(&mut b, 0x4, w.f4);
            w32(&mut b, 0x1ec, w.d1ec);
            w16(&mut b, 0x244, w.w244 as u16);
            w16(&mut b, 0xc2, w.wc2 as u16);
        }
        if let Some(Some(first)) = self.dynamic_flags.get(&slot) {
            let element = o.block(&[*first, 0, 0, 0])?;
            w32(&mut b, 0x5c, 1);
            w32(&mut b, 0x60, element);
        }
        if let Some(v) = self.vehicles.get(&slot) {
            w32(&mut b, 0x1ec, v.definition.flags);
            w16(&mut b, 0x1f0, v.definition.kind as u16);
            let seats = elements(&v.seat_flags, 0xb0, |e, f| w32(e, 0, *f));
            let addr = if seats.is_empty() { 0 } else { o.block(&seats)? };
            w32(&mut b, 0x1c8, v.seat_flags.len() as u32);
            w32(&mut b, 0x1cc, addr);
        }
        Ok(b)
    }

    /// Writes the loaded views as tag data in guest memory from `heap` up, and points the guest's
    /// globals at them: the scenario (`[0x4e0350]`), the structure bsp (`[0x4e0348]`), the globals
    /// tag (`[0x4e034c]`) and the tag index with its entries. [`AiTags::load`] over the result gives
    /// these views again (except where the module doc says a view loses something). The harness
    /// calls it after the stores are laid out.
    pub fn write_guest<M: MemMut + ?Sized>(&self, m: &mut M, heap: &mut u32) -> Result<(), MemFault> {
        let mut o = Out { m, heap };

        // The tags.
        let mut slots: std::collections::BTreeSet<u16> = std::collections::BTreeSet::new();
        slots.extend(self.characters.keys());
        slots.extend(self.l2.chars.keys());
        slots.extend(self.styles.keys());
        slots.extend(self.vehicles.keys());
        slots.extend(self.unit_words.keys());
        slots.extend(self.dynamic_flags.keys());
        slots.extend(self.f238.keys());
        slots.extend(self.limit_e6.keys());
        slots.extend(self.flags_bc.keys());
        slots.extend(self.f_d0.keys());
        if let Some(&last) = slots.last() {
            let count = usize::from(last) + 1;
            let entries = o.alloc(count * 0x10);
            for &slot in &slots {
                let group = self.group_of(slot).expect("a slot with a view has a group");
                let data = match &group {
                    b"char" => self.write_char(&mut o, slot)?,
                    b"styl" => {
                        let s = &self.styles[&slot];
                        let mut b = vec![0u8; 0x40];
                        w16(&mut b, 0x24, s.word_24);
                        w16(&mut b, 0x20, s.word_20 as u16);
                        for (i, pick) in s.picks.iter().enumerate() {
                            w8(&mut b, 0x29 + i, *pick);
                        }
                        w8(&mut b, 0x31, s.byte_31);
                        w8(&mut b, 0x32, s.byte_32);
                        b
                    }
                    _ => self.write_definition(&mut o, slot)?,
                };
                let at = o.block(&data)?;
                let e = entries + u32::from(slot) * 0x10;
                o.put32(e, u32::from_be_bytes(group))?;
                o.put32(e + 4, self.datum_of(slot))?;
                o.put32(e + 8, at)?;
                o.put32(e + 0xc, data.len() as u32)?;
            }
            let mut index = vec![0u8; 0x20];
            w32(&mut index, 0x18, count as u32);
            let index_at = o.block(&index)?;
            o.put32(TAG_INDEX.base, index_at)?;
            o.put32(TAG_ENTRIES.base, entries)?;
        }

        // The scenario.
        if self.flocks.is_some() || self.style_palette.is_some() || !self.squad_styles.is_empty() || self.l2.zone0_point_counts.is_some() {
            let mut root = vec![0u8; 0x360];
            let at = o.alloc(root.len());
            if let Some(flocks) = &self.flocks {
                let data = elements(flocks, 0x84, |b, f| {
                    w16(b, 0x0, f.bsp as u16);
                    wf(b, 0x1c, f.f1c);
                    w16(b, 0x32, f.max_objects as u16);
                });
                w32(&mut root, 0x350, flocks.len() as u32);
                w32(&mut root, 0x354, if data.is_empty() { 0 } else { o.block(&data)? });
            }
            if let Some(palette) = &self.style_palette {
                let data = elements(palette, 8, |b, d| w32(b, 4, *d));
                w32(&mut root, 0x150, palette.len() as u32);
                w32(&mut root, 0x154, if data.is_empty() { 0 } else { o.block(&data)? });
            }
            if !self.squad_styles.is_empty() {
                let levels = &self.squad_levels;
                let rows: Vec<(i16, i16)> = self.squad_styles.iter().enumerate().map(|(i, s)| (*s, levels.get(i).copied().unwrap_or(0))).collect();
                let data = elements(&rows, 0x7c, |b, (s, l)| {
                    w16(b, 0x20, *s as u16);
                    w16(b, 0x28, *l as u16);
                });
                w32(&mut root, 0x240, self.squad_styles.len() as u32);
                w32(&mut root, 0x244, o.block(&data)?);
            }
            if let Some(Some(counts)) = &self.l2.zone0_point_counts {
                let mut areas = vec![0u8; counts.len() * 0x30];
                for (i, &count) in counts.iter().enumerate() {
                    let mut points = vec![0u8; count.max(0) as usize * 0x3c];
                    if let Some(area) = self.l2.zone0_points.get(i) {
                        for (j, p) in area.iter().enumerate().take(count.max(0) as usize) {
                            for (k, w) in p.iter().enumerate() {
                                w32(&mut points, j * 0x3c + 0x20 + 4 * k, *w);
                            }
                        }
                    }
                    let addr = if points.is_empty() { 0 } else { o.block(&points)? };
                    w32(&mut areas, i * 0x30 + 0x20, count as u32);
                    w32(&mut areas, i * 0x30 + 0x24, addr);
                }
                let mut zone = vec![0u8; 0x80];
                w32(&mut zone, 0, counts.len() as u32);
                w32(&mut zone, 4, if areas.is_empty() { 0 } else { o.block(&areas)? });
                w32(&mut root, 0x1d8, 1);
                w32(&mut root, 0x1dc, o.block(&zone)?);
            }
            o.put(at, &root)?;
            o.put32(SCENARIO_AT, at)?;
        }

        // The structure bsp.
        if self.bsp.is_some() || self.l2.bsp_sound.is_some() {
            let mut head = vec![0u8; 0x230];
            let at = o.alloc(head.len());
            let sound = self.l2.bsp_sound.as_ref();
            let regions = self.bsp.as_ref().map_or(0, |b| b.region_planes.len());
            if let (Some(s), Some(_)) = (sound, &self.bsp) {
                if s.clusters as usize != regions {
                    panic!(
                        "sim-ai: AiTags::write_guest: the bsp's cluster block ({regions}) and its sound tables ({}) share the count at +0x9c",
                        s.clusters
                    );
                }
            }
            let clusters = sound.map_or(regions as i32, |s| s.clusters);
            w32(&mut head, 0x9c, clusters as u32);
            if let Some(b) = &self.bsp {
                if !b.region_planes.is_empty() {
                    let data = elements(&b.region_planes, 0xb0, |e, v| w8(e, 0x70, *v));
                    w32(&mut head, 0xa0, o.block(&data)?);
                }
                if !b.planes.is_empty() {
                    let data = elements(&b.planes, 0x18, |e, p| {
                        w16(e, 0x2, p.word as u16);
                        for (i, v) in p.plane.iter().enumerate() {
                            wf(e, 0x4 + 4 * i, *v);
                        }
                    });
                    w32(&mut head, 0x64, b.planes.len() as u32);
                    w32(&mut head, 0x68, o.block(&data)?);
                }
            }
            if let Some(s) = sound {
                let pairs = (i64::from(s.clusters) * (i64::from(s.clusters) - 1) / 2).clamp(0, 0x100_0000) as usize;
                if let Some(f) = &s.fine {
                    let mut e = vec![0u8; 0x2c];
                    wf(&mut e, 4, f.near);
                    wf(&mut e, 8, f.far);
                    if !f.bits.is_empty() {
                        let mut bits: Vec<u8> = f.bits.iter().flat_map(|w| w.to_le_bytes()).collect();
                        bits.resize(bits.len().max(pairs.div_ceil(32) * 4), 0);
                        w32(&mut e, 0x20, o.block(&bits)?);
                    }
                    if !f.distance.is_empty() {
                        let mut dist = f.distance.clone();
                        dist.resize(dist.len().max(pairs), 0);
                        w32(&mut e, 0x28, o.block(&dist)?);
                    }
                    w32(&mut head, 0x224, 1);
                    w32(&mut head, 0x228, o.block(&e)?);
                }
                if !s.rows.is_empty() {
                    let rows: Vec<u8> = s.rows.iter().flat_map(|w| w.to_le_bytes()).collect();
                    w32(&mut head, 0x58, o.block(&rows)?);
                }
                if let Some(c) = &s.coarse {
                    let mut coarse = c.clone();
                    coarse.resize(coarse.len().max(pairs), 0);
                    w32(&mut head, 0xe8, o.block(&coarse)?);
                }
            }
            o.put(at, &head)?;
            o.put32(BSP_AT, at)?;
        }

        // The globals tag.
        if self.hold.is_some() || self.ai_block.is_some() || self.globals_floats.is_some() {
            let mut root = vec![0u8; 0x100];
            let at = o.alloc(root.len());
            let hold = self.hold.flatten();
            let block = self.ai_block.flatten();
            let floats = self.globals_floats.flatten();
            if hold.is_some() || block.is_some() || floats.is_some() {
                let mut first = vec![0u8; 0x160];
                if let Some((a, b)) = hold {
                    wf(&mut first, 0x158, a);
                    wf(&mut first, 0x15c, b);
                }
                if let Some(f) = floats {
                    for (at, v) in crate::tags::GLOBALS_FLOAT_OFFSETS.iter().zip(f) {
                        wf(&mut first, *at, v);
                    }
                }
                if let Some(s) = block {
                    let mut w = vec![0u8; 0xc];
                    wf(&mut w, 0, s.f0);
                    wf(&mut w, 4, s.f4);
                    wf(&mut w, 8, s.f8);
                    w32(&mut first, 0x120, 1);
                    w32(&mut first, 0x124, o.block(&w)?);
                }
                w32(&mut root, 0xc8, 1);
                w32(&mut root, 0xcc, o.block(&first)?);
            }
            o.put(at, &root)?;
            o.put32(GLOBALS_AT, at)?;
        }
        Ok(())
    }
}
