//! The `h1mv` store entry and the mark that names it
//! (docs/games/h1/physics.md, "Data kept from Halo 1").
//!
//! The entry is a tag of its own group, keyed `halo1\<path>.h1mv` beside the
//! converted `vehi` or `bipd`. Its root is Halo 2's form (data fields of 8
//! bytes: length, address); each part is one data field holding Halo 1's
//! bytes ([`super`]):
//!
//! | Root | Field |
//! |---|---|
//! | `+0x00` `u16` | [`Kind`] |
//! | `+0x02` `u16` | [`VERSION`] |
//! | `+0x04` data | `phys` (empty for a biped, and for a vehicle that names none) |
//! | `+0x0c` data | `vehicle` or `biped` |
//! | `+0x14` data | `unit` |
//! | `+0x1c` data | `materials` |
//! | `+0x24` data | `nodes` |
//! | `+0x2c` data | `player` (empty when the `matg` holds no player information) |
//! | `+0x34` data | `tail` (empty for a biped) |
//!
//! The converted object names its entry in the spare word pair at
//! `obje +0xa4` ([`MARK_AT`]): the four characters `H1MV`, then the entry's
//! datum. Halo 2 keeps an always-empty block there (V: every disc object,
//! docs/formats/tags/objects.md, "The shared `obje` header"), the route
//! `H1PC` and `H1PP` take for effects
//! (`crates/games/h1-tags/src/attachment.rs`).

use map::build::Block;

use super::{Error, Result, biped, materials, nodes, phys, player, tail, unit, vehicle};

/// The entry's group.
pub const GROUP: [u8; 4] = *b"h1mv";
/// The mark at [`MARK_AT`] of a converted object whose movement is Halo 1's.
pub const MARK: u32 = u32::from_le_bytes(*b"H1MV");
/// `obje +0xa4`: the mark.
pub const MARK_AT: usize = 0xa4;
/// `obje +0xa8`: the entry's datum.
pub const ID_AT: usize = 0xa8;

/// The root's layout version.
pub const VERSION: u16 = 3;
/// Root bytes.
pub const ROOT_LEN: usize = 0x3c;
/// `u16`: [`Kind`].
pub const KIND: usize = 0x00;
/// `u16`: [`VERSION`].
pub const VERSION_AT: usize = 0x02;
/// The seven data fields, in part order.
pub const PARTS: [usize; 7] = [0x04, 0x0c, 0x14, 0x1c, 0x24, 0x2c, 0x34];
/// Bytes of a data field.
pub const DATA_LEN: usize = 8;

/// Which step the entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// 0: the vehicle step; the words are the [`vehicle`] part.
    Vehicle,
    /// 1: the biped step; the words are the [`biped`] part.
    Biped,
}

impl Kind {
    fn word(self) -> u16 {
        match self {
            Kind::Vehicle => 0,
            Kind::Biped => 1,
        }
    }
}

/// An `h1mv` entry: its kind and its seven parts' bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub phys: Vec<u8>,
    /// The `vehicle` part for a vehicle, the `biped` part for a biped.
    pub words: Vec<u8>,
    pub unit: Vec<u8>,
    pub materials: Vec<u8>,
    pub nodes: Vec<u8>,
    /// The `matg` player information's head ([`player`]); empty for none.
    pub player: Vec<u8>,
    /// The `tail` part for a vehicle; empty for a biped.
    pub tail: Vec<u8>,
}

/// An entry's parts, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub phys: Option<phys::Phys>,
    pub vehicle: Option<vehicle::Vehicle>,
    pub biped: Option<biped::Biped>,
    pub unit: unit::Unit,
    pub materials: Vec<materials::Terrain>,
    pub nodes: Vec<String>,
    pub player: Option<player::Player>,
    /// A vehicle's `tail` part; a biped's is empty and reads as the
    /// default (nothing named, no suspension).
    pub tail: tail::TailWords,
}

impl Entry {
    /// Every part through its reader. This is the converter's check: a
    /// type word past 6 ([`Error::UnknownType`]) is an error.
    pub fn read(&self) -> Result<Read> {
        let (vehicle, biped) = match self.kind {
            Kind::Vehicle => (Some(vehicle::Vehicle::read(&self.words)?), None),
            Kind::Biped => (None, Some(biped::Biped::read(&self.words)?)),
        };
        // A vehicle with no `phys` is one Halo 1 runs no physics for: the
        // vehicle update `0x39450` tests `vehi +0x8c` against none first.
        let phys = (!self.phys.is_empty()).then(|| phys::Phys::read(&self.phys)).transpose()?;
        let tail = match self.kind {
            Kind::Vehicle => tail::TailWords::read(&self.tail)?,
            Kind::Biped if self.tail.is_empty() => tail::TailWords::default(),
            Kind::Biped => return Err(Error::Entry("a biped entry with a tail part")),
        };
        Ok(Read {
            phys,
            vehicle,
            biped,
            unit: unit::Unit::read(&self.unit)?,
            materials: materials::read(&self.materials)?,
            nodes: nodes::read(&self.nodes)?,
            player: player::read(&self.player)?,
            tail,
        })
    }

    fn parts(&self) -> [&[u8]; 7] {
        [&self.phys, &self.words, &self.unit, &self.materials, &self.nodes, &self.player, &self.tail]
    }

    /// The root's bytes: kind, version, and each data field's length (its
    /// address is the build's, zero here).
    pub fn root(&self) -> Vec<u8> {
        let mut r = vec![0u8; ROOT_LEN];
        r[KIND..KIND + 2].copy_from_slice(&self.kind.word().to_le_bytes());
        r[VERSION_AT..VERSION_AT + 2].copy_from_slice(&VERSION.to_le_bytes());
        for (at, p) in PARTS.iter().zip(self.parts()) {
            r[*at..*at + 4].copy_from_slice(&(p.len() as u32).to_le_bytes());
        }
        r
    }

    /// The entry as a tag to build: the root and one data fixup per part.
    pub fn to_block(&self) -> Block {
        let mut b = Block::new(self.root());
        for (at, p) in PARTS.iter().zip(self.parts()) {
            b.data(*at as u32, Block::new(p.to_vec()));
        }
        b
    }

    /// The entry from its root's bytes, with `data(length, address)` giving
    /// a data field's bytes (an empty field asks for nothing).
    pub fn from_root(root: &[u8], data: &dyn Fn(u32, u32) -> Option<Vec<u8>>) -> Result<Entry> {
        if root.len() < ROOT_LEN {
            return Err(Error::TooShort { part: "h1mv root", len: root.len(), need: ROOT_LEN });
        }
        let word = |at: usize| u32::from_le_bytes(root[at..at + 4].try_into().expect("4 bytes"));
        let half = |at: usize| u16::from_le_bytes([root[at], root[at + 1]]);
        let kind = match half(KIND) {
            0 => Kind::Vehicle,
            1 => Kind::Biped,
            _ => return Err(Error::Entry("an unknown kind")),
        };
        if half(VERSION_AT) != VERSION {
            return Err(Error::Entry("an unknown root version"));
        }
        let mut parts = PARTS.iter().map(|&at| {
            let (len, address) = (word(at), word(at + 4));
            if len == 0 {
                return Ok(Vec::new());
            }
            match data(len, address) {
                Some(d) if d.len() == len as usize => Ok(d),
                _ => Err(Error::Entry("a part's data does not resolve")),
            }
        });
        let mut next = || parts.next().expect("seven parts");
        Ok(Entry {
            kind,
            phys: next()?,
            words: next()?,
            unit: next()?,
            materials: next()?,
            nodes: next()?,
            player: next()?,
            tail: next()?,
        })
    }
}

/// The Halo 1 tags an entry is made from, each its tag data.
#[derive(Clone, Copy, Debug)]
pub struct Sources<'a> {
    /// The `vehi` or `bipd`.
    pub object: &'a [u8],
    /// Its `phys` (`obje +0x80`), if it names one.
    pub phys: Option<&'a [u8]>,
    /// Its model (`obje +0x28`, a `mod2`), if it names one.
    pub model: Option<&'a [u8]>,
    /// The map's globals (`matg`).
    pub matg: &'a [u8],
    /// The animation graph a vehicle names (`obje +0x38`, an `antr`), if
    /// it names one.
    pub graph: Option<&'a [u8]>,
}

/// The entry for a Halo 1 object, every part checked ([`Entry::read`]).
/// `resolve` gives a block's elements in the map the sources are from.
pub fn from_halo1(kind: Kind, s: &Sources<'_>, resolve: &super::Resolve<'_>) -> Result<Entry> {
    let e = Entry {
        kind,
        phys: s.phys.map(|p| phys::part(p, resolve)).transpose()?.unwrap_or_default(),
        words: match kind {
            Kind::Vehicle => vehicle::part(s.object)?,
            Kind::Biped => biped::part(s.object, resolve)?,
        },
        unit: unit::part(s.object)?,
        materials: materials::part(s.matg, resolve)?,
        nodes: s.model.map(|m| nodes::part(m, resolve)).transpose()?.unwrap_or_default(),
        player: player::part(s.matg, resolve)?,
        tail: match kind {
            Kind::Vehicle => tail::part(s.object, s.graph, s.matg, resolve)?,
            Kind::Biped => Vec::new(),
        },
    };
    e.read()?;
    Ok(e)
}

/// A powered mass point flag (`phys::powered::FLAGS`, bit 6): antigravity,
/// the lift a hover or flying routine holds the vehicle up with.
const ANTIGRAVITY: u32 = 1 << 6;

/// One ground point of a vehicle with Halo 2's drive (a friction or
/// anti-gravity point), in the object's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundPoint {
    pub position: [f32; 3],
    pub radius: f32,
    /// It has ground friction (Halo 2's powered bit): it rides a powered
    /// mass point.
    pub powered: bool,
    /// It holds the vehicle up (a Halo 2 anti-gravity point): it rides
    /// a powered mass point with the antigravity flag.
    pub lifts: bool,
}

/// One suspension animation of a vehicle with Halo 2's drive, in its
/// graph's order: the point whose ground distance drives it, and that
/// distance at full extension and full compression (below the point,
/// positive, as Halo 2's graph holds them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundSuspension {
    /// An index into [`GroundPoints::points`].
    pub point: usize,
    pub extension: f32,
    pub compression: f32,
}

/// A vehicle with Halo 2's drive, as [`from_halo2_points`] reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundPoints {
    /// Its physics model's mass.
    pub mass: f32,
    /// Its model's node 0, the one node the mass points ride.
    pub root_node: String,
    pub points: Vec<GroundPoint>,
    /// Its graph's suspension animations.
    pub suspension: Vec<GroundSuspension>,
    /// Its own wheel circumference; 0 keeps the donor's.
    pub wheel_circumference: f32,
    /// Its points are its physics bodies' spheres, not contact points (a
    /// flier with none of its own, Halo 2's Banshee): the mass points are
    /// the donor's laid out about them ([`from_halo2_points`]).
    pub bodies: bool,
}

/// The entry for a vehicle with Halo 2's drive under Halo 1's step, the
/// level build's `vehicle.drive` (docs/dev/cross-game-data.md): geometry
/// the vehicle's own, tuning `donor`'s (a Halo 1 vehicle of the same type).
///
/// | Part | From |
/// |---|---|
/// | `phys` root | the donor's, its mass the vehicle's, its centre of mass the points' middle (across the ground the lifting points' middle when every point lifts, [`balance_lift`]), its moments and inertial matrices scaled by the mass ratio; its powered mass points the donor's, an antigravity one's strength scaled by the donor's lifting points on it over the vehicle's |
/// | `phys` mass points | one per own point, in the vehicle's order, at its place and radius, on node 0: each a copy of the donor's matching point, its mass scaled by the mass ratio ([`matches`]); a lifting point rides an antigravity powered mass point (its match's, else the donor's first), a point with ground friction its match's powered mass point (else the one its half's points ride, else the donor's first), any other none |
/// | `phys` mass points of a vehicle whose points are its bodies ([`GroundPoints::bodies`]) | each of the donor's, in its order, laid out about the bodies' middle as it lies about the donor's centre of mass, its radius and powered mass point the donor's, its mass scaled by the mass ratio |
/// | `vehicle` | the donor's, the wheel circumference the vehicle's own when it has one (the step's wheel travel wraps on it and the vehicle's graph and functions divide by it) |
/// | `unit`, `materials`, `player` | the donor's, whole |
/// | `nodes` | the vehicle's node 0 |
/// | `tail` | the donor's flags and terminal velocity; one suspension animation per own one ([`halo1_depths`]), its animation its index in the graph |
///
/// The vehicle names the entry with [`write_mark`]; the caller adds the
/// datum. A donor with no `phys`, no mass point, or no mass, and a
/// vehicle with no point or no mass, are errors; so is a suspension
/// animation naming no point.
pub fn from_halo2_points(body: &GroundPoints, donor: &Entry) -> Result<Entry> {
    if donor.kind != Kind::Vehicle {
        return Err(Error::Entry("the donor is not a vehicle's entry"));
    }
    if donor.phys.is_empty() {
        return Err(Error::Entry("the donor has no phys"));
    }
    if body.points.is_empty() {
        return Err(Error::Entry("the vehicle has no ground points"));
    }
    let blocks = super::split(phys::PART, &donor.phys, phys::ROOT_LEN, &phys::KEPT)?;
    let read = phys::Phys::read(&donor.phys)?;
    if read.points.is_empty() {
        return Err(Error::Entry("the donor has no mass points"));
    }
    if !(read.mass > 0.0 && read.mass.is_finite()) || !(body.mass > 0.0 && body.mass.is_finite()) {
        return Err(Error::Entry("the donor or the vehicle has no mass"));
    }
    let by = body.mass / read.mass;
    let put = |d: &mut [u8], at: usize, v: f32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let get = |d: &[u8], at: usize| f32::from_le_bytes(d[at..at + 4].try_into().expect("4 bytes"));

    let mut root = donor.phys[..phys::ROOT_LEN].to_vec();
    put(&mut root, phys::MASS, body.mass);
    let n = body.points.len() as f32;
    let middle_of_points: [f32; 3] = std::array::from_fn(|a| body.points.iter().map(|p| p.position[a]).sum::<f32>() / n);
    for (a, mid) in middle_of_points.iter().enumerate() {
        put(&mut root, phys::CENTER_OF_MASS + 4 * a, *mid);
        let moment = get(&root, phys::MOMENTS + 4 * a) * by;
        put(&mut root, phys::MOMENTS + 4 * a, moment);
    }
    let count = if body.bodies { read.points.len() } else { body.points.len() };
    root[phys::MASS_POINTS..phys::MASS_POINTS + 4].copy_from_slice(&(count as u32).to_le_bytes());
    let mut matrices = blocks[0].to_vec();
    for w in matrices.chunks_exact_mut(4) {
        let v = f32::from_le_bytes([w[0], w[1], w[2], w[3]]) * by;
        w.copy_from_slice(&v.to_le_bytes());
    }

    // Physics bodies are no contact points: one lifting point at a body's
    // sphere is a ball the vehicle balances on in any pose, and with no
    // driver's power to lift it (the flying routine scales its antigravity
    // and torque by the power) it tips over and rolls. The donor's own
    // mass points, a vehicle of the same type, are laid out about the
    // bodies' middle as they lie about the donor's centre of mass, with
    // their radii, riders and masses (scaled by the mass ratio).
    let laid_out = body.bodies.then(|| {
        let mut points = Vec::with_capacity(read.points.len() * phys::MASS_POINT_LEN);
        for (d, from) in read.points.iter().enumerate() {
            let mut m = blocks[2][d * phys::MASS_POINT_LEN..(d + 1) * phys::MASS_POINT_LEN].to_vec();
            m[phys::point::NAME..phys::point::NAME + 32].fill(0);
            let name = format!("point {d}");
            m[phys::point::NAME..phys::point::NAME + name.len()].copy_from_slice(name.as_bytes());
            m[phys::point::NODE..phys::point::NODE + 2].copy_from_slice(&0i16.to_le_bytes());
            put(&mut m, phys::point::MASS, from.mass * by);
            for a in 0..3 {
                put(&mut m, phys::point::POSITION + 4 * a, middle_of_points[a] + (from.position[a] - read.center_of_mass[a]));
            }
            points.extend(m);
        }
        points
    });

    // The donor's points in two pools, its lift points (those riding a
    // powered mass point with the antigravity flag) and the rest, each by
    // half; a pool the donor lacks is all its points.
    let middle = |xs: &mut dyn Iterator<Item = f32>| {
        let (lo, hi) = xs.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
        (lo + hi) / 2.0
    };
    let antigravity = |i: i16| {
        usize::try_from(i).ok().and_then(|i| read.powered.get(i)).is_some_and(|q| q.flags & ANTIGRAVITY != 0)
    };
    let all: Vec<usize> = (0..read.points.len()).collect();
    let (lifting, rest): (Vec<usize>, Vec<usize>) = all.iter().partition(|&&i| antigravity(read.points[i].powered));
    let pool = |ids: Vec<usize>| -> [Vec<usize>; 2] {
        let ids = if ids.is_empty() { all.clone() } else { ids };
        let mid = middle(&mut ids.iter().map(|&i| read.points[i].position[0]));
        let (front, back): (Vec<usize>, Vec<usize>) = ids.iter().partition(|&&i| read.points[i].position[0] >= mid);
        [front, back]
    };
    let pools = [pool(rest), pool(lifting)];
    let first_lift = (0..read.powered.len()).find(|&i| read.powered[i].flags & ANTIGRAVITY != 0);
    let own_mid = middle(&mut body.points.iter().map(|p| p.position[0]));
    let mut taken = [[[0usize; 2]; 2]; 2];
    let mut points = Vec::with_capacity(body.points.len() * phys::MASS_POINT_LEN);
    // The antigravity powered mass point each lifting point rides.
    let mut lift_rides: Vec<(usize, i16)> = Vec::new();
    for (i, p) in body.points.iter().enumerate() {
        let (which, side) = (usize::from(p.lifts), usize::from(p.position[0] < own_mid));
        let half = &pools[which][side];
        let want = (!p.lifts).then_some(p.powered);
        let (d, half_rides) = matches(&read, half, want, &mut taken[which][side][usize::from(p.powered)], i);
        let from = &read.points[d];
        let mut m = blocks[2][d * phys::MASS_POINT_LEN..(d + 1) * phys::MASS_POINT_LEN].to_vec();
        m[phys::point::NAME..phys::point::NAME + 32].fill(0);
        let name = format!("point {i}");
        m[phys::point::NAME..phys::point::NAME + name.len()].copy_from_slice(name.as_bytes());
        let powered: i16 = if p.lifts {
            match first_lift {
                _ if antigravity(from.powered) => from.powered,
                Some(q) => q as i16,
                None if from.powered >= 0 => from.powered,
                None => i16::from(!read.powered.is_empty()) - 1,
            }
        } else if !p.powered {
            -1
        } else if rides(&read, d) {
            from.powered
        } else {
            half_rides.unwrap_or(0)
        };
        m[phys::point::POWERED..phys::point::POWERED + 2].copy_from_slice(&powered.to_le_bytes());
        if p.lifts && antigravity(powered) {
            lift_rides.push((i, powered));
        }
        m[phys::point::NODE..phys::point::NODE + 2].copy_from_slice(&0i16.to_le_bytes());
        put(&mut m, phys::point::MASS, from.mass * by);
        for a in 0..3 {
            put(&mut m, phys::point::POSITION + 4 * a, p.position[a]);
        }
        put(&mut m, phys::point::RADIUS, p.radius);
        points.extend(m);
    }
    let mut powered_part = blocks[1].to_vec();
    if !body.bodies {
        balance_lift(&read, &mut powered_part, &mut root, body, &lift_rides);
    }
    let points = laid_out.unwrap_or(points);
    let mut phys_part = root;
    phys_part.extend(matrices);
    phys_part.extend(powered_part);
    phys_part.extend(points);

    let mut node = vec![0u8; nodes::NAME_LEN];
    let name = body.root_node.as_bytes();
    let len = name.len().min(nodes::NAME_LEN - 1);
    node[..len].copy_from_slice(&name[..len]);
    let mut tail_part =
        donor.tail.get(..tail::HEAD_LEN).ok_or(Error::Entry("the donor's tail is short"))?.to_vec();
    tail_part[tail::COUNT..tail::COUNT + 4].copy_from_slice(&(body.suspension.len() as u32).to_le_bytes());
    if !body.suspension.is_empty() {
        // Suspension animations are the vehicle's own graph's: it has one.
        let flags = u32::from_le_bytes(tail_part[tail::FLAGS..tail::FLAGS + 4].try_into().expect("4 bytes"));
        tail_part[tail::FLAGS..tail::FLAGS + 4].copy_from_slice(&(flags | tail::flag::GRAPH).to_le_bytes());
    }
    for (i, s) in body.suspension.iter().enumerate() {
        body.points.get(s.point).ok_or(Error::Entry("a suspension animation names no point"))?;
        let (extension, compression) = halo1_depths(s.extension, s.compression);
        let point = i16::try_from(s.point).map_err(|_| Error::Entry("a suspension point past i16"))?;
        let animation = i16::try_from(i).map_err(|_| Error::Entry("a suspension animation past i16"))?;
        tail_part.extend_from_slice(&point.to_le_bytes());
        tail_part.extend_from_slice(&animation.to_le_bytes());
        tail_part.extend_from_slice(&extension.to_le_bytes());
        tail_part.extend_from_slice(&compression.to_le_bytes());
        tail_part.resize(tail_part.len() + tail::SUSPENSION_LEN - 12, 0);
    }
    let mut words = donor.words.clone();
    if body.wheel_circumference > 0.0 {
        let at = vehicle::WHEEL_CIRCUMFERENCE;
        let w = words.get_mut(at..at + 4).ok_or(Error::Entry("the donor's vehicle words are short"))?;
        w.copy_from_slice(&body.wheel_circumference.to_le_bytes());
    }
    let e = Entry {
        kind: Kind::Vehicle,
        phys: phys_part,
        words,
        unit: donor.unit.clone(),
        materials: donor.materials.clone(),
        nodes: node,
        player: donor.player.clone(),
        tail: tail_part,
    };
    e.read()?;
    Ok(e)
}

/// Halo 1's antigravity lifts each point riding a powered mass point by
/// that powered point's strength times the whole mass
/// (`h1_sim::physics::forces::antigravity`, `0x84376`), whatever the
/// point's own mass, so the donor's strengths hold its weight up on its
/// own count of lifting points. A made vehicle with fewer would sag onto
/// its hull, one with more float: each antigravity powered point's
/// strength (`powered`, the donor's block) is scaled by the donor's points
/// riding it over the vehicle's (`lift_rides`: each lifting point and the
/// powered point it rides). When every point lifts (a hover vehicle or a
/// flier with no ground point), the centre of mass (`root`) is moved
/// across the ground to the lifting points' middle weighed by their
/// strengths, where equal lifts balance and the vehicle hovers level
/// rather than pitched onto its heavier end; its height stays the points'
/// middle.
fn balance_lift(read: &phys::Phys, powered: &mut [u8], root: &mut [u8], body: &GroundPoints, lift_rides: &[(usize, i16)]) {
    if lift_rides.is_empty() {
        return;
    }
    let strength_at = |q: usize| q * phys::POWERED_LEN + phys::powered::ANTIGRAVITY;
    let get = |d: &[u8], at: usize| f32::from_le_bytes(d[at..at + 4].try_into().expect("4 bytes"));
    let put = |d: &mut [u8], at: usize, v: f32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for q in 0..read.powered.len() {
        let own = lift_rides.iter().filter(|r| usize::try_from(r.1).ok() == Some(q)).count();
        let donor = read.points.iter().filter(|p| usize::try_from(p.powered).ok() == Some(q)).count();
        if own == 0 || donor == 0 || strength_at(q) + 4 > powered.len() {
            continue;
        }
        let s = get(powered, strength_at(q)) * donor as f32 / own as f32;
        put(powered, strength_at(q), s);
    }
    if !body.points.iter().all(|p| p.lifts) {
        return;
    }
    let (mut w, mut c) = (0.0f32, [0.0f32; 2]);
    for &(i, q) in lift_rides {
        let Some(at) = usize::try_from(q).ok().map(strength_at).filter(|at| at + 4 <= powered.len()) else { continue };
        let s = get(powered, at);
        let p = body.points[i].position;
        w += s;
        c[0] += s * p[0];
        c[1] += s * p[1];
    }
    if !(w > 0.0 && w.is_finite()) {
        return;
    }
    for (a, sum) in c.iter().enumerate() {
        put(root, phys::CENTER_OF_MASS + 4 * a, sum / w);
    }
}

/// Whether the donor's mass point `i` rides one of its powered mass points.
fn rides(read: &phys::Phys, i: usize) -> bool {
    usize::try_from(read.points[i].powered).is_ok_and(|q| q < read.powered.len())
}

/// The donor point own point `i` copies, from `half` (its pool's half, by
/// the donor's points' indices), the `k`th (cycling) of the half's points
/// that ride a powered mass point when `want` is `Some(true)` (a point
/// with ground friction: a tyre or tread takes a tyre or tread, so the
/// steering turns the front ones one way and the back ones the other as
/// the donor's do), of those that ride none for `Some(false)`, of all of
/// them for `None` (a lifting point) or when the half has none of the
/// kind. Also the powered mass point the half's first riding point rides,
/// for a point whose match rides none. An empty half takes the donor's
/// `i`th point, cycling.
pub fn matches(read: &phys::Phys, half: &[usize], want: Option<bool>, k: &mut usize, i: usize) -> (usize, Option<i16>) {
    let half_rides = half.iter().find(|&&d| rides(read, d)).map(|&d| read.points[d].powered);
    let kind: Vec<usize> = match want {
        Some(w) => half.iter().copied().filter(|&d| rides(read, d) == w).collect(),
        None => Vec::new(),
    };
    let from = if kind.is_empty() { half } else { &kind[..] };
    let d = if from.is_empty() { i % read.points.len() } else { from[*k % from.len()] };
    *k += 1;
    (d, half_rides)
}

/// A suspension animation's ground depths in Halo 1's form (`e`, `c`),
/// from Halo 2's (`extension`, `compression`: distances below the point,
/// positive): negated.
///
/// Halo 1's `0x369f0` casts from `P + U (c - com_z - (e - c))` along
/// `U * 2 (e - c)`, `P` the point placed by the pose at the centre of mass
/// (so `P - com_z U` is the point itself), and weighs the animation
/// `clamp(2 (1 - t))`; Halo 2's `f6670` weighs it `1 - (d - compression) /
/// (extension - compression)` for a ground `d` below the marker. With
/// `e = -extension` and `c = -compression` the two agree for every `d`
/// (the ray runs from `extension - 2 compression` above the point to
/// `extension` below it), as Halo 1's own graphs hold them (the warthog's
/// -0.314 and -0.135 where Halo 2's holds 0.308 and 0.132): the made
/// vehicle's graph moves its wheels as Halo 2 moves them.
pub fn halo1_depths(extension: f32, compression: f32) -> (f32, f32) {
    (-extension, -compression)
}

/// The entry's datum a converted object's root names at [`MARK_AT`], when
/// it carries the mark.
pub fn marked(definition: &[u8]) -> Option<u32> {
    let w = |at: usize| definition.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
    (w(MARK_AT)? == MARK).then_some(w(ID_AT)?)
}

/// Writes the mark into a converted object's root; the datum at [`ID_AT`]
/// is the caller's fixup.
pub fn write_mark(definition: &mut [u8]) {
    definition[MARK_AT..MARK_AT + 4].copy_from_slice(&MARK.to_le_bytes());
}
