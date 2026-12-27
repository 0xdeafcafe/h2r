//! A level's decals where a map keeps them: the scenario's rows, and the
//! rows each structure BSP has of the ones in its clusters, which are the
//! ones the game makes at load (docs/formats/tags/structure-bsp.md,
//! "Decals").
//!
//! A decal lies on a surface and its direction points into it. Both kinds
//! of row hold the direction as a yaw and a pitch of one signed byte each,
//! 127 a half turn of yaw and a quarter turn of pitch.
use crate::collision::Bsp;
use crate::geometry::TagView;
use crate::pathfinding::SBSP_COLLISION_FIELD;
use crate::structure::Cluster;
use crate::{Error, Result};
use map::{Map, TagId};
use std::f32::consts::{FRAC_PI_2, PI};
use std::io::{Read, Seek};

/// `scnr`: the scenario's decal rows.
pub const SCENARIO_FIELD: usize = 0x138;
/// `sbsp`: the rows of its decals, in the order of its clusters.
pub const FIELD: usize = 0xf4;
/// `sbsp`: its clusters.
pub const CLUSTERS_FIELD: usize = 0x9c;
/// A cluster's first decal and how many it has, a word each.
pub const RUN: usize = 0x7c;
/// `sbsp`: the cluster of each leaf of its collision.
const LEAVES_FIELD: usize = 0x2c;
const LEAF: usize = 8;
/// How far out of its surface a structure's decal starts.
const OUT: f32 = 0.1;
/// How far off its surface a decal's cluster is looked for, a little
/// further each time: the surface is where two leaves meet.
const OFF: [f32; 4] = [OUT, 0.02, 0.3, 0.6];
/// The first decal of a cluster that has none.
const NONE: i16 = -1;

/// A row's bytes, the scenario's or a structure's.
pub type Row = [u8; 0x10];

/// The yaw and pitch of a decal on a surface that faces `normal`.
pub fn turn_onto(normal: [f32; 3]) -> [i8; 2] {
    let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
    let into = normal.map(|v| if length > 0.0 { -v / length } else { 0.0 });
    let byte = |angle: f32, full: f32| (angle * 127.0 / full).round().clamp(-127.0, 127.0) as i8;
    let flat = into[0].hypot(into[1]);
    let yaw = if flat > 1e-4 {
        into[1].atan2(into[0])
    } else {
        0.0
    };
    [byte(yaw, PI), byte(into[2].atan2(flat), FRAC_PI_2)]
}

/// The way a decal faces, into its surface.
pub fn direction([yaw, pitch]: [i8; 2]) -> [f32; 3] {
    let yaw = f32::from(yaw) * PI / 127.0;
    let pitch = f32::from(pitch) * FRAC_PI_2 / 127.0;
    [
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        pitch.sin(),
    ]
}

fn floats(row: &Row, at: usize) -> [f32; 3] {
    std::array::from_fn(|i| {
        f32::from_le_bytes(
            row[at + 4 * i..at + 4 * i + 4]
                .try_into()
                .expect("four bytes"),
        )
    })
}

/// The scenario's row of palette entry `palette` at `at`.
pub fn row(palette: i16, turn: [i8; 2], at: [f32; 3]) -> Row {
    let mut out = [0; 0x10];
    out[..2].copy_from_slice(&palette.to_le_bytes());
    out[2..4].copy_from_slice(&turn.map(|b| b as u8));
    for (to, v) in out[4..].chunks_exact_mut(4).zip(at) {
        to.copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn at_and_way(row: &Row) -> ([f32; 3], [f32; 3]) {
    (floats(row, 4), direction([row[2] as i8, row[3] as i8]))
}

/// The structure's row of a scenario's: none for a decal of no palette
/// entry, or of one past what its byte can name.
pub fn built(row: &Row) -> Option<Row> {
    let palette = u8::try_from(i16::from_le_bytes([row[0], row[1]])).ok()?;
    let (at, way) = at_and_way(row);
    let mut out = [0; 0x10];
    for (i, to) in out[..12].chunks_exact_mut(4).enumerate() {
        to.copy_from_slice(&(at[i] - way[i] * OUT).to_le_bytes());
    }
    out[0xc] = palette;
    out[0xe..].copy_from_slice(&row[2..4]);
    Some(out)
}

/// Whether two of a structure's rows are one decal: a shipped row's place
/// is rounded another way than [`built`]'s.
fn is_same(a: &Row, b: &Row) -> bool {
    a[0xc..] == b[0xc..]
        && floats(a, 0)
            .iter()
            .zip(floats(b, 0))
            .all(|(a, b)| (a - b).abs() < 0.01)
}

/// The rows of `was` that `now` lacks and the ones it adds, each as often
/// as it is there.
pub fn changed(was: &[Row], now: &[Row]) -> (Vec<Row>, Vec<Row>) {
    let mut gone = was.to_vec();
    let mut new = Vec::new();
    for row in now {
        match gone.iter().position(|r| r == row) {
            Some(i) => drop(gone.remove(i)),
            None => new.push(*row),
        }
    }
    (gone, new)
}

/// An `sbsp`'s bytes from its root, with the ordinary metadata after them
/// when one of the arrays [`StructureDecals`] reads was moved there by an
/// earlier save: an array that outgrew its place.
pub fn read_structure<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Vec<u8>> {
    let root = map.tag(bsp)?.location.ok_or(map::Error::NoTagData)?.address;
    let mut bytes = map.read_tag_bytes(bsp)?;
    let Some(space) = map.metadata_space() else {
        return Ok(bytes);
    };
    let Some(moved) = first_moved(&bytes, root).filter(|a| {
        a.checked_sub(space.virtual_base)
            .is_some_and(|n| n < space.size)
    }) else {
        return Ok(bytes);
    };
    let from = moved - space.virtual_base;
    let rest = map.read_file_range(
        space.file_offset + u64::from(from),
        u64::from(space.size - from),
    )?;
    bytes.resize((moved - root) as usize, 0);
    bytes.extend(rest);
    Ok(bytes)
}

/// The lowest address past the end of a structure's own `bytes`, which
/// start at `root`, that an array [`StructureDecals`] reads is at.
pub fn first_moved(bytes: &[u8], root: u32) -> Option<u32> {
    let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let array = |at: usize| word(at).filter(|n| *n > 0).and_then(|_| word(at + 4));
    let inside = |a: u32| {
        a.checked_sub(root)
            .map(|n| n as usize)
            .filter(|n| *n < bytes.len())
    };
    let collision = array(SBSP_COLLISION_FIELD).and_then(inside);
    let of_collision = collision
        .into_iter()
        .flat_map(|at| (0..Bsp::STRUCTURE_SIZE / 8).map(move |i| at + 8 * i));
    [FIELD, CLUSTERS_FIELD, LEAVES_FIELD, SBSP_COLLISION_FIELD]
        .into_iter()
        .chain(of_collision)
        .filter_map(array)
        .filter(|a| *a >= root && inside(*a).is_none())
        .min()
}

/// One structure's decals, by the cluster each is in.
#[derive(Clone, Debug)]
pub struct StructureDecals {
    runs: Vec<Vec<Row>>,
    /// Rows no cluster has. They stay, after the rest.
    loose: Vec<Row>,
    collision: Bsp,
    leaves: Vec<i16>,
}

impl StructureDecals {
    /// Read them off the whole of an `sbsp`.
    pub fn read(view: &TagView<'_>) -> Result<Self> {
        let root = view.at(0, FIELD + 8)?;
        let rows: Vec<Row> = view
            .block(root, FIELD, 0x10)?
            .into_iter()
            .map(|r| r.try_into().expect("a row"))
            .collect();
        let mut taken = vec![false; rows.len()];
        let word = |b: &[u8], at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        let mut runs = Vec::new();
        for cluster in view.block(root, CLUSTERS_FIELD, Cluster::SIZE)? {
            let (first, count) = (word(cluster, RUN), word(cluster, RUN + 2));
            let mut run = Vec::new();
            if first >= 0 && count > 0 {
                let from = first as usize;
                let own = from..from + count as usize;
                let (Some(rows), Some(taken)) = (rows.get(own.clone()), taken.get_mut(own)) else {
                    return Err(Error::Invalid(
                        "a cluster has decals its structure does not",
                    ));
                };
                run.extend_from_slice(rows);
                taken.fill(true);
            }
            runs.push(run);
        }
        let field = view.block(root, SBSP_COLLISION_FIELD, Bsp::STRUCTURE_SIZE)?;
        let field = field
            .first()
            .ok_or(Error::Invalid("a structure with no collision"))?;
        let at = field.as_ptr() as usize - view.bytes().as_ptr() as usize;
        Ok(Self {
            runs,
            loose: rows
                .iter()
                .zip(taken)
                .filter(|(_, t)| !t)
                .map(|(r, _)| *r)
                .collect(),
            collision: Bsp::decode_structure(view.bytes(), view.address(), at)?,
            leaves: view
                .block(root, LEAVES_FIELD, LEAF)?
                .iter()
                .map(|l| word(l, 0))
                .collect(),
        })
    }

    fn cluster(&self, row: &Row) -> Option<usize> {
        let (at, way) = at_and_way(row);
        OFF.iter().find_map(|off| {
            let leaf = self
                .collision
                .leaf_at(std::array::from_fn(|i| at[i] - way[i] * off))?;
            let cluster = usize::try_from(*self.leaves.get(leaf as usize)?).ok()?;
            (cluster < self.runs.len()).then_some(cluster)
        })
    }

    /// Take the scenario's rows `gone` out, and lay those of `new` that
    /// are in this structure, marking each in `laid`. Whether anything
    /// changed.
    pub fn change(&mut self, gone: &[Row], new: &[Row], laid: &mut [bool]) -> bool {
        let mut any = false;
        for row in gone.iter().filter_map(built) {
            for run in self.runs.iter_mut().chain([&mut self.loose]) {
                if let Some(i) = run.iter().position(|r| is_same(r, &row)) {
                    run.remove(i);
                    any = true;
                    break;
                }
            }
        }
        for (row, laid) in new.iter().zip(laid) {
            if let (Some(cluster), Some(row)) = (self.cluster(row), built(row)) {
                self.runs[cluster].push(row);
                *laid = true;
                any = true;
            }
        }
        any
    }

    /// Every row, in the order of the clusters.
    pub fn rows(&self) -> Vec<Row> {
        self.runs
            .iter()
            .flatten()
            .chain(&self.loose)
            .copied()
            .collect()
    }

    /// What to write over the clusters of `view`, the structure as it was
    /// read: bytes for [`RUN`] of each cluster whose run is another now,
    /// with their place in the bytes of the clusters.
    pub fn moved_runs(&self, view: &TagView<'_>) -> Result<Vec<(usize, [u8; 4])>> {
        let root = view.at(0, FIELD + 8)?;
        let clusters = view.block(root, CLUSTERS_FIELD, Cluster::SIZE)?;
        let runs = self.runs()?;
        let all = clusters.iter().zip(runs).enumerate();
        Ok(all
            .filter(|(_, (cluster, run))| cluster[RUN..RUN + 4] != run[..])
            .map(|(i, (_, run))| (i * Cluster::SIZE + RUN, run))
            .collect())
    }

    /// What each cluster has at [`RUN`].
    pub fn runs(&self) -> Result<Vec<[u8; 4]>> {
        let mut next = 0usize;
        self.runs
            .iter()
            .map(|run| {
                let word = |n: usize| {
                    i16::try_from(n)
                        .map_err(|_| Error::Invalid("over 32,767 decals in a structure"))
                };
                let first = if run.is_empty() { NONE } else { word(next)? };
                next += run.len();
                let ([a, b], [c, d]) = (first.to_le_bytes(), word(run.len())?.to_le_bytes());
                Ok([a, b, c, d])
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "decal_rows_tests.rs"]
mod tests;
