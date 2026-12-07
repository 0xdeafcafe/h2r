//! The scenario's trigger volumes, and the kill triggers and BSP switches
//! that name them by index: read from the `scnr` root, drawn as oriented
//! boxes and picked by ray (docs/apps/studio/editor.md), and
//! kept as raw blocks the editor edits ([`VolumeBlock`], slice P9;
//! `Session`'s volume edits in `session/volume_edit.rs`).
//!
//! Layouts (docs/tools/scenario-edit/scenario-editor.md, "Trigger volumes, kill
//! triggers and BSP switches"):
//!
//! - Trigger volumes, `+0x108`, stride `0x44`: name (string ID) `+0x0`,
//!   parent object name index (i16, -1 for none) `+0x4`, forward `+0xc`,
//!   up `+0x18`, origin `+0x24`, extents `+0x30`. The origin is a corner
//!   and the extents are full lengths along forward, left and up.
//! - Kill triggers, `+0x230`, stride 2: the trigger volume index (i16).
//! - BSP switches, `+0x130`, stride `0xe`: trigger volume, source BSP and
//!   destination BSP (i16 each).
//!
//! A volume with a parent object keeps its frame relative to that object,
//! which only a running game places, so it is listed and not drawn.
use tags::bytes::{i16_at, u32_at};
use crate::geometry::{Ray, Tri, Vec3, add, cross, dot, scale, sub};

/// The trigger volume block in the scenario root and its element size.
pub const TRIGGER_VOLUMES: (u32, u32) = (0x108, 0x44);
/// The BSP switch block and its element size.
pub const BSP_SWITCHES: (u32, u32) = (0x130, 0xe);
/// The kill trigger block and its element size.
pub const KILL_TRIGGERS: (u32, u32) = (0x230, 0x2);

/// What a trigger volume is drawn as. One box can be all three: every
/// volume is a trigger, and kill triggers and BSP switches name some.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VolumeKind {
    Trigger,
    Kill,
    BspSwitch,
}

impl VolumeKind {
    pub const ALL: [Self; 3] = [Self::Trigger, Self::Kill, Self::BspSwitch];

    /// The name the agent API and the layer list use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Trigger => "trigger",
            Self::Kill => "kill",
            Self::BspSwitch => "bsp_switch",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The block this kind's entries live in: (root offset, stride).
    /// Trigger is the volume block itself; Kill and BspSwitch are the
    /// blocks that name volumes.
    pub const fn block(self) -> (u32, u32) {
        match self {
            Self::Trigger => TRIGGER_VOLUMES,
            Self::Kill => KILL_TRIGGERS,
            Self::BspSwitch => BSP_SWITCHES,
        }
    }

    /// The entry's name in messages.
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Trigger => "trigger volume",
            Self::Kill => "kill trigger",
            Self::BspSwitch => "BSP switch",
        }
    }

    pub(crate) const fn slot(self) -> usize {
        match self {
            Self::Trigger => 0,
            Self::Kill => 1,
            Self::BspSwitch => 2,
        }
    }

    /// Which of a box's kinds wins its colour, label and pick: the most
    /// specific.
    const fn rank(self) -> u8 {
        match self {
            Self::Kill => 0,
            Self::BspSwitch => 1,
            Self::Trigger => 2,
        }
    }
}

/// An oriented box: a corner, two stored directions and full lengths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    /// Full lengths along forward, left and up.
    pub size: Vec3,
}

fn unit(v: Vec3) -> Option<Vec3> {
    let len = dot(v, v).sqrt();
    (len > 1e-6 && len.is_finite()).then(|| scale(v, 1.0 / len))
}

impl Frame {
    /// Unit forward, left and up. `None` for a frame the game could not
    /// draw either: a zero or parallel pair of directions, or a size that
    /// is not positive and finite.
    pub fn axes(&self) -> Option<[Vec3; 3]> {
        if !self.size.iter().all(|v| *v > 0.0 && v.is_finite())
            || !self.origin.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let forward = unit(self.forward)?;
        let left = unit(cross(unit(self.up)?, forward))?;
        Some([forward, left, cross(forward, left)])
    }

    /// The eight corners; corner `i` adds the size along axis `k` where
    /// bit `k` of `i` is set.
    pub fn corners(&self) -> Option<[Vec3; 8]> {
        let axes = self.axes()?;
        Some(std::array::from_fn(|i| {
            (0..3)
                .filter(|k| i & (1 << k) != 0)
                .fold(self.origin, |p, k| add(p, scale(axes[k], self.size[k])))
        }))
    }

    pub fn center(&self) -> Option<Vec3> {
        let c = self.corners()?;
        Some(scale(add(c[0], c[7]), 0.5))
    }

    /// Half the diagonal: the radius of the sphere round the box.
    pub fn radius(&self) -> f32 {
        0.5 * dot(self.size, self.size).sqrt()
    }

    /// The twelve edges.
    pub fn edges(&self) -> Option<Vec<[Vec3; 2]>> {
        let c = self.corners()?;
        let mut out = Vec::with_capacity(12);
        for (i, &from) in c.iter().enumerate() {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    out.push([from, c[i | bit]]);
                }
            }
        }
        Some(out)
    }

    /// The six faces as twelve triangles with outward normals.
    pub fn faces(&self) -> Option<Vec<Tri>> {
        let c = self.corners()?;
        let axes = self.axes()?;
        let mut out = Vec::with_capacity(12);
        for k in 0..3 {
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            for high in [false, true] {
                let base = if high { 1 << k } else { 0 };
                let quad = [base, base | 1 << a, base | 1 << a | 1 << b, base | 1 << b];
                let n = if high { axes[k] } else { scale(axes[k], -1.0) };
                let p = quad.map(|i| c[i]);
                out.push(Tri {
                    p: [p[0], p[1], p[2]],
                    n,
                });
                out.push(Tri {
                    p: [p[0], p[2], p[3]],
                    n,
                });
            }
        }
        Some(out)
    }

    /// The same box with unit forward and up, up made square to forward
    /// (the form the editor writes). `None` when [`Self::axes`] is.
    pub fn squared(&self) -> Option<Self> {
        let [forward, _, up] = self.axes()?;
        Some(Self {
            forward,
            up,
            ..*self
        })
    }

    /// The box with its centre at `center`, its axes `forward` and `up`
    /// (squared as [`Self::squared`]) and full lengths `size`.
    pub fn around(center: Vec3, forward: Vec3, up: Vec3, size: Vec3) -> Option<Self> {
        let probe = Self {
            origin: [0.0; 3],
            forward,
            up,
            size,
        };
        let axes = probe.axes()?;
        let half = (0..3).fold([0.0; 3], |p, k| add(p, scale(axes[k], 0.5 * size[k])));
        Self {
            origin: sub(center, half),
            ..probe
        }
        .squared()
    }

    /// A column-major model matrix whose columns are forward, left and up
    /// scaled by the size, then the centre: the gizmo's view of the box.
    pub fn matrix(&self) -> Option<[f32; 16]> {
        let axes = self.axes()?;
        let c = self.center()?;
        let [f, l, u] = std::array::from_fn(|k| scale(axes[k], self.size[k]));
        Some([
            f[0], f[1], f[2], 0.0, l[0], l[1], l[2], 0.0, u[0], u[1], u[2], 0.0, c[0], c[1], c[2],
            1.0,
        ])
    }

    /// The box a [`Self::matrix`] describes after the gizmo moved, turned
    /// or stretched it. `None` for a degenerate matrix.
    pub fn from_matrix(m: &[f32; 16]) -> Option<Self> {
        let col = |k: usize| [m[4 * k], m[4 * k + 1], m[4 * k + 2]];
        let len = |v: Vec3| dot(v, v).sqrt();
        let size = [len(col(0)), len(col(1)), len(col(2))];
        Self::around([m[12], m[13], m[14]], col(0), col(2), size)
    }

    /// Distance along the ray to where it enters the box. A ray that
    /// starts inside does not hit it, so a camera inside a large volume
    /// still clicks what is in front of it.
    pub fn hit(&self, ray: &Ray) -> Option<f32> {
        let axes = self.axes()?;
        let local = sub(ray.origin, self.origin);
        let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
        for k in 0..3 {
            let o = dot(local, axes[k]);
            let d = dot(ray.dir, axes[k]);
            if d.abs() < 1e-9 {
                if o < 0.0 || o > self.size[k] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((0.0 - o) / d, (self.size[k] - o) / d);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        (near <= far && near > 0.0).then_some(near)
    }
}

/// One volume block's elements as raw bytes, the way [`crate::Scenario`]
/// keeps a placement block. The editor keeps its own list of these three
/// blocks rather than adding them to `map::scenario_layout`'s `BLOCKS`,
/// which Forge documents share (docs/apps/studio/editor.md).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VolumeBlock {
    /// Virtual address of element 0 in the source (0 when it was empty).
    pub address: u32,
    pub(crate) entries: Vec<Vec<u8>>,
    pub(crate) original: Vec<Vec<u8>>,
}

impl VolumeBlock {
    pub(crate) fn new(address: u32, entries: Vec<Vec<u8>>) -> Self {
        Self {
            address,
            original: entries.clone(),
            entries,
        }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn entry(&self, index: usize) -> Option<&[u8]> {
        self.entries.get(index).map(Vec::as_slice)
    }
    pub fn entries(&self) -> &[Vec<u8>] {
        &self.entries
    }
    /// Elements the source block holds: up to this many fit in place.
    pub fn capacity(&self) -> usize {
        self.original.len()
    }
    pub fn is_modified(&self) -> bool {
        self.entries != self.original
    }
}

fn put_vec3(e: &mut [u8], o: usize, v: Vec3) {
    for (k, x) in v.into_iter().enumerate() {
        e[o + 4 * k..o + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
    }
}

/// A trigger volume entry with `frame` written over `like` (every other
/// byte kept), or a new one: string ID 0 for its name, no parent object.
pub fn trigger_entry(like: Option<&[u8]>, frame: &Frame) -> Vec<u8> {
    let mut e = match like {
        Some(b) => b.to_vec(),
        None => {
            let mut e = vec![0; TRIGGER_VOLUMES.1 as usize];
            e[4..6].copy_from_slice(&(-1i16).to_le_bytes());
            e
        }
    };
    put_vec3(&mut e, 0xc, frame.forward);
    put_vec3(&mut e, 0x18, frame.up);
    put_vec3(&mut e, 0x24, frame.origin);
    put_vec3(&mut e, 0x30, frame.size);
    e
}

/// A kill trigger entry naming trigger volume `volume`.
pub fn kill_entry(volume: i16) -> Vec<u8> {
    volume.to_le_bytes().to_vec()
}

/// The trigger volume an entry of a kill trigger or BSP switch names.
pub(crate) fn named_volume(entry: &[u8]) -> i16 {
    i16_at(entry, 0)
}

pub(crate) fn set_named_volume(entry: &mut [u8], volume: i16) {
    entry[0..2].copy_from_slice(&volume.to_le_bytes());
}

/// The frame a trigger volume entry holds.
pub fn entry_frame(entry: &[u8]) -> Frame {
    Frame {
        forward: vec3_at(entry, 0xc),
        up: vec3_at(entry, 0x18),
        origin: vec3_at(entry, 0x24),
        size: vec3_at(entry, 0x30),
    }
}

/// One trigger volume.
#[derive(Clone, Debug, PartialEq)]
pub struct TriggerVolume {
    /// The name's string ID, and its text when the map's table has it.
    pub name_id: u32,
    pub name: Option<String>,
    /// The object name index the frame is relative to, if any.
    pub parent: Option<u16>,
    pub frame: Frame,
}

impl TriggerVolume {
    /// World space: no parent object.
    pub fn in_world(&self) -> bool {
        self.parent.is_none()
    }
}

/// One BSP switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BspSwitch {
    pub volume: i16,
    pub from: i16,
    pub to: i16,
}

impl BspSwitch {
    pub(crate) fn entry(self) -> Vec<u8> {
        let mut entry = vec![0; BSP_SWITCHES.1 as usize];
        entry[0..2].copy_from_slice(&self.volume.to_le_bytes());
        entry[2..4].copy_from_slice(&self.from.to_le_bytes());
        entry[4..6].copy_from_slice(&self.to.to_le_bytes());
        entry
    }
}

/// An entry that names a trigger volume by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// Kill trigger `index`.
    Kill(usize),
    /// BSP switch `index`, from one BSP to another.
    BspSwitch { index: usize, from: i16, to: i16 },
}

impl Holder {
    pub fn kind(self) -> VolumeKind {
        match self {
            Self::Kill(_) => VolumeKind::Kill,
            Self::BspSwitch { .. } => VolumeKind::BspSwitch,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Kill(i) | Self::BspSwitch { index: i, .. } => i,
        }
    }

    /// "kill trigger 0", "BSP switch 1 (BSP 0 to 1)".
    pub fn describe(self) -> String {
        match self {
            Self::Kill(i) => format!("kill trigger {i}"),
            Self::BspSwitch { index, from, to } => {
                format!("BSP switch {index} (BSP {from} to {to})")
            }
        }
    }
}

/// The scenario's volumes. A block that does not read leaves all three
/// empty and says why in [`Self::error`]; the placements still open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volumes {
    pub triggers: Vec<TriggerVolume>,
    /// The trigger volume index each kill trigger names.
    pub kills: Vec<i16>,
    pub switches: Vec<BspSwitch>,
    pub error: Option<String>,
}

fn vec3_at(b: &[u8], o: usize) -> Vec3 {
    std::array::from_fn(|k| f32::from_bits(u32_at(b, o + 4 * k)))
}

impl Volumes {
    /// From the three blocks' elements (each at its stride).
    pub fn from_rows(triggers: &[Vec<u8>], kills: &[Vec<u8>], switches: &[Vec<u8>]) -> Self {
        Self {
            triggers: triggers
                .iter()
                .map(|e| TriggerVolume {
                    name_id: u32_at(e, 0),
                    name: None,
                    parent: u16::try_from(i16_at(e, 4)).ok(),
                    frame: entry_frame(e),
                })
                .collect(),
            kills: kills.iter().map(|e| i16_at(e, 0)).collect(),
            switches: switches
                .iter()
                .map(|e| BspSwitch {
                    volume: i16_at(e, 0),
                    from: i16_at(e, 2),
                    to: i16_at(e, 4),
                })
                .collect(),
            error: None,
        }
    }

    pub fn failed(why: impl Into<String>) -> Self {
        Self {
            error: Some(why.into()),
            ..Self::default()
        }
    }

    /// Name each volume from the map's string-ID table (index in the low
    /// 24 bits).
    pub fn resolve_names(&mut self, strings: &[Option<String>]) {
        for v in &mut self.triggers {
            v.name = strings
                .get((v.name_id & 0x00ff_ffff) as usize)
                .cloned()
                .flatten()
                .filter(|s| !s.is_empty());
        }
    }

    /// Name each volume through `name`, by its string ID.
    pub fn name_with(&mut self, name: impl Fn(u32) -> Option<String>) {
        for v in &mut self.triggers {
            v.name = name(v.name_id);
        }
    }

    /// The entries that name trigger volume `index`.
    pub fn holders(&self, index: usize) -> Vec<Holder> {
        let names = |v: i16| usize::try_from(v).ok() == Some(index);
        let kills = self
            .kills
            .iter()
            .enumerate()
            .filter(|(_, v)| names(**v))
            .map(|(i, _)| Holder::Kill(i));
        let switches = self
            .switches
            .iter()
            .enumerate()
            .filter(|(_, s)| names(s.volume))
            .map(|(i, s)| Holder::BspSwitch {
                index: i,
                from: s.from,
                to: s.to,
            });
        kills.chain(switches).collect()
    }

    /// The kinds trigger volume `index` is drawn as, most specific first.
    pub fn kinds(&self, index: usize) -> Vec<VolumeKind> {
        if index >= self.triggers.len() {
            return Vec::new();
        }
        let mut out: Vec<VolumeKind> = self.holders(index).iter().map(|h| h.kind()).collect();
        out.push(VolumeKind::Trigger);
        out.sort_by_key(|k| k.rank());
        out.dedup();
        out
    }

    /// How many boxes a layer of `kind` has: every volume for triggers,
    /// the distinct volumes the kill triggers or switches name otherwise.
    pub fn count(&self, kind: VolumeKind) -> usize {
        (0..self.triggers.len())
            .filter(|&i| self.kinds(i).contains(&kind))
            .count()
    }

    /// The name, or the volume's index when the map has no text for it.
    pub fn label(&self, index: usize) -> String {
        match self.triggers.get(index).and_then(|v| v.name.as_deref()) {
            Some(name) => name.to_owned(),
            None => format!("trigger volume {index}"),
        }
    }

    /// The viewport label: the name, then each holder.
    pub fn caption(&self, index: usize) -> String {
        let mut text = self.label(index);
        for h in self.holders(index) {
            match h {
                Holder::Kill(_) => text.push_str(" · kill"),
                Holder::BspSwitch { from, to, .. } => {
                    text.push_str(&format!(" · BSP {from} to {to}"));
                }
            }
        }
        text
    }

    /// The nearest world-space box the ray enters among those with a kind
    /// `shown` accepts.
    pub fn pick(&self, ray: &Ray, shown: impl Fn(VolumeKind) -> bool) -> Option<(f32, usize)> {
        self.pick_filtered(ray, shown, |_| true)
    }

    pub(crate) fn pick_filtered(
        &self,
        ray: &Ray,
        shown: impl Fn(VolumeKind) -> bool,
        accepts: impl Fn(usize) -> bool,
    ) -> Option<(f32, usize)> {
        self.triggers
            .iter()
            .enumerate()
            .filter(|(i, v)| accepts(*i) && v.in_world() && self.kinds(*i).into_iter().any(&shown))
            .filter_map(|(i, v)| v.frame.hit(ray).map(|t| (t, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(origin: Vec3, forward: Vec3, size: Vec3) -> Frame {
        Frame {
            origin,
            forward,
            up: [0.0, 0.0, 1.0],
            size,
        }
    }

    fn row(name: u32, parent: i16, f: &Frame) -> Vec<u8> {
        let mut e = vec![0u8; 0x44];
        e[0..4].copy_from_slice(&name.to_le_bytes());
        e[4..6].copy_from_slice(&parent.to_le_bytes());
        for (at, v) in [
            (0xc, f.forward),
            (0x18, f.up),
            (0x24, f.origin),
            (0x30, f.size),
        ] {
            for k in 0..3 {
                e[at + 4 * k..at + 4 * k + 4].copy_from_slice(&v[k].to_le_bytes());
            }
        }
        e
    }

    #[test]
    fn a_box_starts_at_its_corner_and_runs_along_forward_left_and_up() {
        // Turned a quarter: forward is +y, so left is -x.
        let f = frame([10.0, 0.0, 0.0], [0.0, 2.0, 0.0], [4.0, 2.0, 1.0]);
        let c = f.corners().unwrap();
        assert_eq!(c[0], [10.0, 0.0, 0.0]);
        assert_eq!(c[1], [10.0, 4.0, 0.0]);
        assert_eq!(c[2], [8.0, 0.0, 0.0]);
        assert_eq!(c[4], [10.0, 0.0, 1.0]);
        assert_eq!(f.center().unwrap(), [9.0, 2.0, 0.5]);
        assert_eq!(f.edges().unwrap().len(), 12);
        let faces = f.faces().unwrap();
        assert_eq!(faces.len(), 12);
        // Every face's normal points away from the centre.
        let centre = f.center().unwrap();
        for t in &faces {
            assert!(dot(sub(t.p[0], centre), t.n) > 0.0, "{t:?}");
        }
        for bad in [[0.0, 1.0, 1.0], [1.0, f32::NAN, 1.0]] {
            assert!(frame([0.0; 3], [1.0, 0.0, 0.0], bad).corners().is_none());
        }
        assert!(frame([0.0; 3], [0.0, 0.0, 3.0], [1.0; 3]).axes().is_none());
    }

    #[test]
    fn a_ray_through_a_box_picks_it_and_one_from_inside_does_not() {
        let f = frame([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [4.0, 2.0, 1.0]);
        let toward = |origin: Vec3, to: Vec3| Ray {
            origin,
            dir: crate::geometry::normalize(sub(to, origin)),
        };
        let centre = f.center().unwrap();
        let t = f.hit(&toward([9.0, 2.0, 20.0], centre)).unwrap();
        assert!((t - 19.0).abs() < 1e-4, "{t}");
        assert!(f.hit(&toward([9.0, 2.0, 20.0], [30.0, 2.0, 0.5])).is_none());
        assert!(f.hit(&toward(centre, [0.0; 3])).is_none());
        // Pointing away.
        assert!(f.hit(&toward([9.0, 2.0, 20.0], [9.0, 2.0, 40.0])).is_none());
    }

    #[test]
    fn kill_triggers_and_switches_name_the_volumes_they_draw() {
        let a = frame([0.0; 3], [1.0, 0.0, 0.0], [2.0; 3]);
        let b = frame([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0; 3]);
        let parented = frame([20.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0; 3]);
        let mut switch = vec![0u8; 0xe];
        switch[0..2].copy_from_slice(&0i16.to_le_bytes());
        switch[2..4].copy_from_slice(&1i16.to_le_bytes());
        switch[4..6].copy_from_slice(&2i16.to_le_bytes());
        let mut v = Volumes::from_rows(
            &[
                row(1, -1, &a),
                row(0x0300_0002, -1, &b),
                row(0, 4, &parented),
            ],
            &[1i16.to_le_bytes().to_vec(), 9i16.to_le_bytes().to_vec()],
            &[switch],
        );
        v.resolve_names(&[Some(String::new()), Some("door".into()), Some("pit".into())]);
        assert_eq!(v.label(0), "door");
        assert_eq!(v.label(1), "pit");
        assert_eq!(v.label(2), "trigger volume 2");
        assert_eq!(v.triggers[2].parent, Some(4));
        assert_eq!(v.holders(1), [Holder::Kill(0)]);
        assert_eq!(v.kinds(1), [VolumeKind::Kill, VolumeKind::Trigger]);
        assert_eq!(v.kinds(0), [VolumeKind::BspSwitch, VolumeKind::Trigger]);
        assert_eq!(v.caption(0), "door · BSP 1 to 2");
        // The kill trigger naming volume 9 names nothing that exists.
        assert_eq!(v.count(VolumeKind::Kill), 1);
        assert_eq!(v.count(VolumeKind::Trigger), 3);

        let down = |x: f32| Ray {
            origin: [x, 1.0, 30.0],
            dir: [0.0, 0.0, -1.0],
        };
        assert_eq!(v.pick(&down(11.0), |_| true).map(|h| h.1), Some(1));
        assert_eq!(
            v.pick(&down(11.0), |k| k == VolumeKind::Kill).map(|h| h.1),
            Some(1)
        );
        assert_eq!(v.pick(&down(1.0), |k| k == VolumeKind::Kill), None);
        // A parented volume's frame is not in world space: never picked.
        assert_eq!(v.pick(&down(21.0), |_| true), None);
    }

    /// The invented map's two volumes, kill trigger and BSP switch read
    /// back through the scenario, and a session picks and frames them.
    #[test]
    fn the_fixture_volumes_read_pick_and_frame() {
        use crate::fixture::{self, VOLUMES};
        use crate::layers::{LayerId, Layers};
        use crate::{MapSource, Scenario, Session};

        let bytes = fixture::fixture_with_volumes();
        let mut map = map::Map::from_reader(std::io::Cursor::new(bytes.clone())).unwrap();
        let volumes = Scenario::read(&mut map).unwrap().volumes;
        assert_eq!(volumes.error, None);
        assert_eq!(volumes.triggers.len(), 2);
        for (v, (origin, forward, size)) in volumes.triggers.iter().zip(VOLUMES) {
            assert_eq!(v.frame.origin, origin);
            assert_eq!(v.frame.forward, forward);
            assert_eq!(v.frame.size, size);
            assert!(v.in_world());
        }
        assert_eq!(volumes.holders(1), [Holder::Kill(0)]);
        assert_eq!(
            volumes.holders(0),
            [Holder::BspSwitch {
                index: 0,
                from: 0,
                to: 1
            }]
        );
        // The plain fixture has none, and reads as before.
        let mut plain = map::Map::from_reader(std::io::Cursor::new(fixture::fixture())).unwrap();
        assert_eq!(
            Scenario::read(&mut plain).unwrap().volumes,
            Volumes::default()
        );

        let dir =
            std::env::temp_dir().join(format!("scenario-edit-volumes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("volumes.map");
        std::fs::write(&path, &bytes).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        // Straight down through the turned box's middle.
        let kill = volumes.triggers[1].frame.center().unwrap();
        let ray = Ray {
            origin: add(kill, [0.0, 0.0, 50.0]),
            dir: [0.0, 0.0, -1.0],
        };
        let mut layers = Layers::default();
        assert_eq!(ed.pick_volume(&ray, &layers), None, "hidden by default");
        LayerId::VOLUMES.into_iter().for_each(|id| layers.set(id, true));
        assert_eq!(ed.pick_volume(&ray, &layers), Some(1));
        layers.set(LayerId::Volume(VolumeKind::Trigger), false);
        assert_eq!(
            ed.pick_volume(&ray, &layers),
            Some(1),
            "the Kill layer still shows it"
        );
        layers.set(LayerId::Volume(VolumeKind::Kill), false);
        assert_eq!(
            ed.pick_volume(&ray, &layers),
            None,
            "a hidden volume is not picked"
        );

        layers.set_solo(Some(LayerId::Volume(VolumeKind::Kill)));
        assert_eq!(ed.pick_volume(&ray, &layers), Some(1));
        assert_eq!(ed.pick_filtered_volume(&ray, &layers, |i| i != 1), None);
        layers.set_solo(Some(LayerId::SpawnPoints));
        assert_eq!(ed.pick_volume(&ray, &layers), None);
        layers.set_solo(None);
        assert_eq!(ed.pick_volume(&ray, &layers), None);

        ed.select(Some((crate::BlockKind::Weapons, 0)));
        ed.select_volume(Some(1));
        assert_eq!(ed.selected(), None, "a volume replaces the placements");
        assert_eq!(ed.selected_volume(), Some(1));
        let (centre, radius) = ed.selection_sphere().unwrap();
        assert_eq!(centre, kill);
        assert!((radius - volumes.triggers[1].frame.radius()).abs() < 1e-6);
        ed.select(Some((crate::BlockKind::Weapons, 0)));
        assert_eq!(
            ed.selected_volume(),
            None,
            "a placement replaces the volume"
        );
    }
}
