//! Where things are: the script points, the firing positions and their
//! areas, the cameras, the titles and the seats a script can name.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};
use std::ops::Range;

use h1_store::Refs;
use h3_convert::structure::key;
use h3_map::tag::Struct;
use h3_map::{H3Map, TagId};
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::blocks::{at, floats, index, int, name32, put_rows, put3, rows, split, text};
use crate::losses::Losses;

/// One of Halo 2's structures: a zone set, or one collision part of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The mission's zone set it stands for.
    pub zone: usize,
    /// The others whose rooms are its own too.
    pub shared: Vec<usize>,
    pub members: Vec<Member>,
}

/// One of the mission's structures inside a [`Slot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its row in the mission's structures.
    pub bsp: usize,
    pub clusters: Range<usize>,
    /// Its walkable sectors among the slot's, when all of them are there.
    pub sectors: Option<Range<usize>>,
    /// Whether the slot has all of its collision.
    pub whole: bool,
}

/// The first structure that holds all of the mission's `bsp`, else the
/// first that holds any of it.
pub fn home(slots: &[Slot], bsp: usize) -> Option<(usize, &Member)> {
    let held = || slots.iter().enumerate().filter_map(|(i, s)| Some((i, s.members.iter().find(|m| m.bsp == bsp)?)));
    held().find(|(_, m)| m.sectors.is_some()).or_else(|| held().next())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub name: String,
    pub position: [f32; 3],
    pub facing: [f32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointSet {
    pub name: String,
    pub bsp: Option<usize>,
    pub flags: u32,
    pub points: Vec<Point>,
}

/// The script points, after the sets the level already has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Points {
    pub before: usize,
    pub sets: Vec<PointSet>,
}

const POINT_SETS: (u32, usize) = (0, 0x30);
const POINTS: (u32, usize) = (0x20, 0x3c);

impl Points {
    pub fn read(scenario: &Struct, root: &Block, losses: &mut Losses) -> Self {
        let before = split(root, at::SCRIPTING_DATA).first().map_or(0, |data| split(data, POINT_SETS).len());
        let sets = rows(scenario, "scripting_data").first().map(|d| rows(d, "point_sets")).unwrap_or_default();
        let sets = sets
            .iter()
            .map(|set| {
                let points = rows(set, "points");
                if points.iter().any(|p| int(p, "reference_frame_index") != -1) {
                    losses.add("a script point moves with an object: it stays where the object starts");
                }
                let mut held = BTreeMap::<usize, usize>::new();
                for bsp in points.iter().filter_map(|p| index(p, "bsp_index", 32)) {
                    *held.entry(bsp).or_default() += 1;
                }
                PointSet {
                    name: text(set, "name"),
                    bsp: held.into_iter().max_by_key(|&(_, n)| n).map(|(bsp, _)| bsp),
                    // A set for giants says nothing to Halo 2.
                    flags: int(set, "flags").max(0) as u32 & 0b10,
                    points: points
                        .iter()
                        .map(|p| Point {
                            name: text(p, "name"),
                            position: floats(p, "position"),
                            facing: floats(p, "facing_direction"),
                        })
                        .collect(),
                }
            })
            .collect();
        Self { before, sets }
    }

    /// The points a name reaches: one of a set, or all of it.
    pub fn named(&self, name: &str) -> Vec<(usize, usize)> {
        let (set, point) = name.split_once('/').map_or((name, None), |(s, p)| (s, Some(p)));
        let Some(s) = self.sets.iter().position(|s| s.name.eq_ignore_ascii_case(set)) else { return Vec::new() };
        let points = &self.sets[s].points;
        let Some(point) = point else { return (0..points.len()).map(|p| (s, p)).collect() };
        let named = points.iter().position(|p| p.name.eq_ignore_ascii_case(point));
        let place = named.or_else(|| point.parse().ok().filter(|&p: &usize| p < points.len()));
        place.map(|p| (s, p)).into_iter().collect()
    }

    /// `set/point`, as a script names it.
    pub fn name(&self, (set, point): (usize, usize)) -> String {
        format!("{}/{}", self.sets[set].name, self.sets[set].points[point].name)
    }

    pub fn at(&self, (set, point): (usize, usize)) -> &Point {
        &self.sets[set].points[point]
    }

    /// The value a script holds for it. A set by itself names no point.
    pub fn value(&self, name: &str) -> Option<u32> {
        if !name.contains('/') {
            let set = self.sets.iter().position(|s| s.name.eq_ignore_ascii_case(name))?;
            return Some(((self.before + set) as u32) << 16 | 0xffff);
        }
        let &(set, point) = self.named(name).first()?;
        Some(((self.before + set) as u32) << 16 | point as u32)
    }

    pub fn write(&self, root: &mut Block, slots: &[Slot]) {
        let mut data = split(root, at::SCRIPTING_DATA).into_iter().next().unwrap_or_else(|| Block::zeroed(at::SCRIPTING_DATA.1));
        let mut all = split(&data, POINT_SETS);
        for set in &self.sets {
            let mut b = Block::zeroed(POINT_SETS.1);
            name32(&mut b, 0, &set.name);
            let slot = set.bsp.and_then(|bsp| home(slots, bsp)).map_or(u16::MAX, |(i, _)| i as u16);
            b.put_u16(0x28, slot).put_u16(0x2a, u16::MAX).put_u32(0x2c, set.flags);
            let points = set.points.iter().map(|p| {
                let mut b = Block::zeroed(POINTS.1);
                name32(&mut b, 0, &p.name);
                put3(&mut b, 0x20, p.position);
                // The engine finds the floor under a point it has no surface for.
                b.put_u16(0x2c, u16::MAX)
                    .put_u32(0x30, u32::MAX)
                    .put_f32(0x34, p.facing[0])
                    .put_f32(0x38, p.facing[1]);
                b
            });
            put_rows(&mut b, POINTS, points.collect());
            all.push(b);
        }
        put_rows(&mut data, POINT_SETS, all);
        put_rows(root, at::SCRIPTING_DATA, vec![data]);
    }
}

/// The mission's zones as Halo 2's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zoned {
    /// Every row of each zone: its own, then its copies.
    pub rows: Vec<Vec<u16>>,
    /// Firing positions written, copies too.
    pub positions: usize,
}

/// Every zone with its areas and firing positions: the mission's, in its
/// order, then copies. A Halo 2 zone stands in one structure, and one part
/// of the mission can be in several: a zone of `copied` is written once for
/// each it can be walked in.
pub fn write_zones(
    root: &mut Block,
    scenario: &Struct,
    slots: &[Slot],
    copied: &BTreeSet<usize>,
    losses: &mut Losses,
) -> Zoned {
    let mut out = Zoned::default();
    let mut written = Vec::new();
    let mut copies = Vec::new();
    for (i, zone) in rows(scenario, "zones").iter().enumerate() {
        let positions = rows(zone, "firing_positions");
        let bsp = most(positions);
        let slot = bsp.and_then(|bsp| home(slots, bsp)).map(|(i, _)| i);
        if slot.is_none() && !positions.is_empty() {
            losses.add("a zone stands in a part of the mission that is not built: its actors have no cover there");
        }
        written.push(write_zone(zone, positions, slots, slot, losses));
        out.rows.push(vec![i as u16]);
        out.positions += positions.len();
        if copied.contains(&i) {
            copies.extend(others(slots, bsp, slot).map(|slot| (i, slot)));
        }
    }
    for (i, slot) in copies {
        let Ok(row) = i16::try_from(written.len()) else {
            losses.add("a zone is not copied into every structure it stands in: there are too many");
            break;
        };
        let zone = &rows(scenario, "zones")[i];
        let positions = rows(zone, "firing_positions");
        // What it loses, it lost in its own structure too.
        written.push(write_zone(zone, positions, slots, Some(slot), &mut Losses::default()));
        out.rows[i].push(row as u16);
        out.positions += positions.len();
    }
    put_rows(root, at::ZONES, written);
    out
}

/// The part of the mission most of the positions are in.
fn most(positions: &[Struct]) -> Option<usize> {
    let mut held = BTreeMap::<usize, usize>::new();
    for bsp in positions.iter().filter_map(|p| index(p, "bsp_index", 32)) {
        *held.entry(bsp).or_default() += 1;
    }
    held.into_iter().max_by_key(|&(_, n)| n).map(|(bsp, _)| bsp)
}

/// The structures besides `home` that `bsp` can be walked in.
fn others(slots: &[Slot], bsp: Option<usize>, home: Option<usize>) -> impl Iterator<Item = usize> {
    let walked = move |s: &Slot| s.members.iter().any(|m| Some(m.bsp) == bsp && m.sectors.is_some());
    slots.iter().enumerate().filter(move |(i, s)| Some(*i) != home && walked(s)).map(|(i, _)| i)
}

fn write_zone(
    zone: &Struct,
    positions: &[Struct],
    slots: &[Slot],
    slot: Option<usize>,
    losses: &mut Losses,
) -> Block {
    let members = slot.map(|i| slots[i].members.as_slice()).unwrap_or_default();
    let areas = rows(zone, "areas");
    let mut clusters = vec![[0u32; 16]; areas.len()];
    let mut lost = 0;
    let firing = positions
        .iter()
        .map(|p| {
            let member = index(p, "bsp_index", 32).and_then(|bsp| members.iter().find(|m| m.bsp == bsp));
            let within = |range: &Range<usize>, field: &str| range.clone().nth(usize::try_from(int(p, field)).ok()?);
            let cluster = member.and_then(|m| within(&m.clusters, "cluster_index")).filter(|&c| c < 512);
            let sector = member.and_then(|m| within(m.sectors.as_ref()?, "sector_index"));
            lost += usize::from(sector.is_none() && int(p, "sector_index") != -1);
            let area = index(p, "area_index", areas.len());
            if let (Some(area), Some(c)) = (area, cluster) {
                clusters[area][c / 32] |= 1 << (c % 32);
            }
            let normal: [f32; 2] = floats(p, "normal");
            let mut b = Block::zeroed(0x20);
            put3(&mut b, 0, floats(p, "position"));
            b.put_u16(0xc, u16::MAX)
                // The dynamic cover point is Halo 3's own.
                .put_u16(0xe, int(p, "flags").max(0) as u16 & 0x7f)
                .put_u16(0x10, area.map_or(u16::MAX, |a| a as u16))
                .put_u16(0x12, cluster.map_or(u16::MAX, |c| c as u16))
                .put_u32(0x14, sector.map_or(u32::MAX, |s| s as u32))
                .put_f32(0x18, normal[0])
                .put_f32(0x1c, normal[1]);
            b
        })
        .collect();
    losses.add_many("a firing position is not on the ground of its zone's structure: no one walks to it", lost);
    let areas = areas.iter().zip(clusters).map(|(area, clusters)| {
        let mut b = Block::zeroed(0x88);
        name32(&mut b, 0, &text(area, "name"));
        // `vehicle area` is the first flag in both. The frames and turrets are not.
        b.put_u32(0x20, int(area, "area_flags").max(0) as u32 & 1);
        put3(&mut b, 0x24, floats(area, "relative_mean_point"));
        let count = int(area, "firing_position_count").max(0);
        let first = if count == 0 { -1 } else { int(area, "firing_position_start_index") };
        b.put_u16(0x30, u16::MAX)
            .put_f32(0x34, area.float("standard_deviation").filter(|d| d.is_finite()).unwrap_or(0.0))
            .put_u16(0x38, first as u16)
            .put_u16(0x3a, count as u16)
            .put_u16(0x7c, u16::MAX);
        for (i, word) in clusters.into_iter().enumerate() {
            b.put_u32(0x3c + 4 * i, word);
        }
        b
    });
    let areas = areas.collect();
    let mut b = Block::zeroed(at::ZONES.1);
    name32(&mut b, 0, &text(zone, "name"));
    b.put_u32(0x20, u32::from(slot.is_some())).put_u16(0x24, slot.map_or(u16::MAX, |s| s as u16));
    put_rows(&mut b, (0x28, 0x20), firing);
    put_rows(&mut b, (0x30, 0x88), areas);
    b
}

/// The camera points, by name. Halo 3's rows are Halo 2's but for one word.
pub fn write_cameras(root: &mut Block, scenario: &Struct) -> Vec<String> {
    let mut names = Vec::new();
    let cameras = rows(scenario, "cutscene_camera_points").iter().map(|c| {
        let name = text(c, "name");
        let mut b = Block::zeroed(at::CAMERAS.1);
        b.put_u16(0, int(c, "flags").max(0) as u16).put_u16(2, int(c, "type").max(0) as u16);
        name32(&mut b, 4, &name);
        put3(&mut b, 0x28, floats(c, "position"));
        put3(&mut b, 0x34, floats(c, "orientation"));
        names.push(name);
        b
    });
    let cameras = cameras.collect();
    put_rows(root, at::CAMERAS, cameras);
    names
}

/// Where Halo 2's campaign shows a chapter title: top, left, bottom, right,
/// of a screen of 640 by 480.
const TITLE_PLACE: [u16; 4] = [422, 0, 480, 590];

/// The chapter titles, by name, when the import wrote the text they are in.
pub fn write_titles<R: Read + Seek>(
    root: &mut Block,
    refs: &mut Refs,
    map: &H3Map<R>,
    scenario: &Struct,
    written: &BTreeSet<TagKey>,
    prefix: &str,
) -> Vec<String> {
    let text = scenario.tag_ref("chapter_title_strings").and_then(|r| map.tag_name(r.datum));
    let Some(text) = text.map(|path| key(prefix, FourCC(*b"unic"), path)).filter(|k| written.contains(k)) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let titles = rows(scenario, "cutscene_titles").iter().map(|t| {
        let name = map.string_id(int(t, "name") as u32).unwrap_or_default().to_owned();
        let mut b = Block::zeroed(at::TITLES.1);
        if !name.is_empty() {
            b.string_id(0, &name);
        }
        // Halo 3 lays its titles out on another screen, so they go where Halo 2's
        // campaign has its own, in its own title font. The level's HUD is a
        // multiplayer one, which has no place for a title that names none.
        for (i, edge) in TITLE_PLACE.into_iter().enumerate() {
            b.put_u16(4 + 2 * i as u32, edge);
        }
        b.put_u16(0xc, int(t, "horizontal_justification").clamp(0, 2) as u16).put_u16(0xe, 9).put_u32(0x10, 0x00ff_ffff);
        for (at, field) in [(0x18, "fade_in_time"), (0x1c, "up_time"), (0x20, "fade_out_time")] {
            b.put_f32(at, t.float(field).filter(|s| s.is_finite()).unwrap_or(0.0));
        }
        names.push(name);
        b
    });
    let titles = titles.collect();
    put_rows(root, at::TITLES, titles);
    root.fixups.retain(|f| f.offset != at::TITLE_TEXT);
    root.tag_ref(at::TITLE_TEXT, refs.id(&text));
    names
}

/// The seats the scripts name. A name is a run of rows, each a unit and
/// which of its seats; a converted vehicle keeps its seats' order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seats {
    rows: Vec<(TagKey, u32)>,
    values: BTreeMap<String, u32>,
}

impl Seats {
    /// `named` are the scripts' own: the text, and the run Halo 3 compiled
    /// it to (how many rows, from which).
    pub fn read<R: Read + Seek>(
        map: &H3Map<R>,
        scenario: &Struct,
        named: impl IntoIterator<Item = (String, u32)>,
        written: &BTreeSet<TagKey>,
        prefix: &str,
    ) -> Self {
        let source = rows(scenario, "unit_seats_mapping");
        let mut seats = Self::default();
        for (name, run) in named {
            let (first, count) = ((run & 0xffff) as usize, (run >> 16) as usize);
            let own = source.get(first..first + count).unwrap_or_default().iter().filter_map(|row| {
                let unit = TagId(row.int("unit")? as u32);
                let key = key(prefix, FourCC(*b"vehi"), map.tag_name(unit)?);
                written.contains(&key).then_some((key, row.int("seats")? as u32))
            });
            seats.add(name, own.collect());
        }
        seats
    }

    fn add(&mut self, name: String, own: Vec<(TagKey, u32)>) {
        if own.is_empty() || self.values.contains_key(&name) {
            return;
        }
        self.values.insert(name, (own.len() as u32) << 16 | self.rows.len() as u32);
        self.rows.extend(own);
    }

    pub fn value(&self, name: &str) -> Option<u32> {
        self.values.get(name).copied()
    }

    pub fn write(&self, root: &mut Block, refs: &mut Refs) {
        let rows = self.rows.iter().map(|(unit, seats)| {
            let mut b = Block::zeroed(at::SEATS.1);
            b.tag_id(0, refs.id(unit)).put_u32(4, *seats);
            b
        });
        let rows = rows.collect();
        put_rows(root, at::SEATS, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> Vec<Slot> {
        let member = |bsp, clusters: Range<usize>, sectors: Option<Range<usize>>| Member {
            bsp,
            clusters,
            whole: sectors.is_some(),
            sectors,
        };
        vec![
            Slot { zone: 4, shared: vec![], members: vec![member(0, 0..3, Some(0..9)), member(1, 3..5, None)] },
            Slot { zone: 7, shared: vec![], members: vec![member(1, 0..2, Some(0..6))] },
        ]
    }

    #[test]
    fn a_structure_is_at_home_where_all_of_it_is() {
        let slots = slots();
        assert_eq!(home(&slots, 0).unwrap().0, 0);
        assert_eq!(home(&slots, 1).unwrap().0, 1, "the first slot has only part of it");
        assert!(home(&slots, 2).is_none());
        assert_eq!(others(&slots, Some(1), Some(1)).count(), 0, "no one walks in the first slot's part");
        assert_eq!(others(&slots, Some(0), None).collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn points_follow_the_sets_the_level_has() {
        let mut root = Block::zeroed(0x400);
        let mut data = Block::zeroed(at::SCRIPTING_DATA.1);
        put_rows(&mut data, POINT_SETS, vec![Block::zeroed(POINT_SETS.1)]);
        put_rows(&mut root, at::SCRIPTING_DATA, vec![data]);
        let point = |name: &str, x| Point { name: name.into(), position: [x, 0.0, 0.0], facing: [0.0; 2] };
        let points = Points {
            before: 1,
            sets: vec![PointSet {
                name: "ps_ledge".into(),
                bsp: Some(1),
                flags: 0,
                points: vec![point("p0", 1.0), point("look", 2.0)],
            }],
        };
        assert_eq!(points.value("ps_ledge/look"), Some(1 << 16 | 1));
        assert_eq!(points.value("ps_ledge/1"), Some(1 << 16 | 1), "by its place");
        assert_eq!(points.value("ps_ledge"), Some(1 << 16 | 0xffff));
        assert_eq!(points.value("ps_none/p0"), None);
        assert_eq!(points.named("ps_ledge"), [(0, 0), (0, 1)]);
        points.write(&mut root, &slots());
        let sets = split(&split(&root, at::SCRIPTING_DATA)[0], POINT_SETS);
        assert_eq!(sets.len(), 2);
        assert_eq!(crate::blocks::half(&sets[1], 0x28), 1);
        assert_eq!(split(&sets[1], POINTS).len(), 2);
    }

    #[test]
    fn a_seat_name_is_a_run_of_rows() {
        let unit = |n: &str| TagKey::new(FourCC(*b"vehi"), n);
        let mut seats = Seats::default();
        seats.add("craft_p".into(), vec![(unit("a"), 0b110), (unit("b"), 0b1)]);
        seats.add("craft_d".into(), vec![(unit("a"), 0b1)]);
        seats.add("nowhere".into(), Vec::new());
        assert_eq!(seats.value("craft_p"), Some(2 << 16));
        assert_eq!(seats.value("craft_d"), Some(1 << 16 | 2));
        assert_eq!(seats.value("nowhere"), None);
    }
}
