//! The transport cache file: one per BSP, keyed by map, structure
//! checksum and bake version, little-endian, written outside the
//! repository. It holds every product of "Transport, offline" and the
//! fitted baseline; the fit's report is a JSON file beside it.
use super::V3;
use super::transport::{At, Cell, Footprint, Links, Probe, Receiver, Surfel, Transport};
use anyhow::{Context, Result, bail, ensure};
use level_packs::lightmap_bundle::Transfer;

pub const MAGIC: &[u8; 4] = b"H2GI";
/// Bumped whenever the trace or the layout changes; a cache older than
/// [`TRACE_SINCE`] is refused by name and traced again. Version 10 added
/// the fit's albedo gain ([`Baseline::gain`]), which the live sun's bounce
/// file takes its bounce colours from (`live`); version 11 the fill alone
/// ([`Baseline::fill`]), which the bake adds to its pages; version 12 the
/// placed lights' fitted scales ([`Baseline::lights`]), which the bake
/// lights its texels with; version 13 the cards' and water's trace
/// ([`TRACE_SINCE`]); version 14 the fit's tints (`fit::Unknowns`): a
/// placed light definition's scale is one strength in its `ligh` tag's
/// colour and a glow's one strength on its emission, so 13's fit runs again
/// on its transport; version 15 the smooth-surface trace ([`TRACE_SINCE`]);
/// version 16 the trace from the facets again ([`TRACE_SINCE`]); version
/// 17 the links past the cut folded by direction ([`TRACE_SINCE`]).
pub const VERSION: u32 = 17;
/// The oldest version whose trace this build reads. A version from here
/// to [`VERSION`] whose fit alone differs keeps its transport and has its
/// fit run again ([`read`] gives `None`), never the trace (the longest step
/// and gigabytes of heap: the reason a running game never bakes, `game::lightmap_state`).
/// Version 9 changed the trace: a cluster's sky, and so its sky senders
/// and its rays' links, comes from the lighting selector (0x00130f60), as
/// the receivers' does, not the drawn sky; 8's traces are refused.
/// Version 13 changed it again: palettised cutouts (tree leaves cut out
/// by their P8Bump bump map's alpha) let rays through where they were
/// solid, a ray that meets a card's back face takes the card's surfel
/// rather than counting as a leak (`World::is_card`), and a surfel's
/// normal is its smoothed shading normal (`transport::smooth_normals`),
/// which it gathers about, and a water surface is no surface a ray meets
/// (`World::water`), so the bed under it is lit and seen through it and
/// the transport has no surfel on water; 12's traces are refused.
/// Version 15 changed it again: receivers' and surfels' rays leave the
/// smooth surface over their facets, a texel receiver's spread over its
/// footprint, and a ray below the facet is dropped and drawn again, not
/// mirrored; a surfel's cell faces by its smoothed normal and its position
/// is on that surface; a surfel most of whose rays meet back faces takes
/// its neighbours' links. 13's and 14's traces are refused.
/// Version 16 changed it again: receivers' and surfels' rays leave their
/// facets, not the smooth surface (which rose off large terrain triangles
/// and saw over what shades them), and a surfel's position is on its
/// facet. 15's traces are refused.
/// Version 17 changed the links: a sender dropped past
/// `transport::MAX_LINKS` gives its rays to the kept sender of its kind
/// nearest it in direction, not to all the kept in proportion, which gave
/// the far walls' light and the bounce's share to the near walls and the
/// sky. 16's traces are refused.
pub const TRACE_SINCE: u32 = 17;

pub const FILE: &str = "transport.h2gi";

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub map: String,
    pub map_checksum: u32,
    pub bsp: u32,
    pub structure_checksum: u32,
}

/// The converged solve with the fitted static sources and the fill, in
/// the retail page's stored units (0 to 255 a channel), linear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Baseline {
    pub transfer_gamma: bool,
    pub surfels: Vec<V3>,
    pub receivers: Vec<V3>,
    pub probes: Vec<[V3; 9]>,
    /// The fitted radiance of each sky sender: `skies * SKY_BINS` values,
    /// sky by sky, bin by bin (`Transport::sky_sender` less the surfels).
    pub sky: Vec<V3>,
    /// The fitted scale of each sun (`Sources::suns`' order): its direct
    /// light on a surface facing it, unshadowed.
    pub suns: Vec<V3>,
    /// The fitted scale of each glow group (`Group::Glow`), on the
    /// materials' emission at unit strength.
    pub glows: Vec<V3>,
    /// The fit's gain on every albedo (`fit::Report::gain`): the surfels'
    /// bounce colour is `solve::reflectance` at it.
    pub gain: f32,
    /// Per receiver, the fill alone (`fit::Fitted::fill`): the light the
    /// fitted sources leave under retail, with its bounce. Part of
    /// `receivers`; the bake adds it to its pages ([`Baseline::page_fill`]).
    pub fill: Vec<V3>,
    /// The fitted scale of each placed light definition (`Group::Light`,
    /// `Sources::definitions`' order): its direct light on a surface facing
    /// it at a share of 1 (`transport::light_share`).
    pub lights: Vec<V3>,
}

impl Baseline {
    /// The fitted scale of each sun and glow group, from the fit's
    /// `scales`: `(suns, glows)`, zero for a group the fit has none of.
    pub fn group_scales(scales: &[(crate::Group, V3)], suns: usize, glows: usize) -> (Vec<V3>, Vec<V3>) {
        let (mut s, mut g) = (vec![[0.0; 3]; suns], vec![[0.0; 3]; glows]);
        for &(group, v) in scales {
            match group {
                crate::Group::Sun(k) => s.get_mut(k as usize).into_iter().for_each(|o| *o = v),
                crate::Group::Glow(k) => g.get_mut(k as usize).into_iter().for_each(|o| *o = v),
                _ => {}
            }
        }
        (s, g)
    }

    /// The fitted scale of each of `definitions` placed light definitions,
    /// from the fit's `scales`: zero for one the fit has none of.
    pub fn light_scales(scales: &[(crate::Group, V3)], definitions: usize) -> Vec<V3> {
        let mut l = vec![[0.0; 3]; definitions];
        for &(group, v) in scales {
            if let crate::Group::Light(k) = group
                && let Some(o) = l.get_mut(k as usize)
            {
                *o = v;
            }
        }
        l
    }

    /// The light the bake's paths take, in page units (gpu-lightmaps.md,
    /// "Units"): the fitted sky times `sky_gain`, the surfels and the glows
    /// over `255 pi`, the suns and the placed lights over 255, and the
    /// fit's transfer.
    ///
    /// The solve's sky, surfels and emission are exitance: a receiver's
    /// light is its links' weighted sum, the weights summing to 1, so a
    /// receiver open to a sky of value `S` gathers `S`. A path's are
    /// radiance, a texel's irradiance `pi` times their mean
    /// (`accumulate`), so they take the solve's over `pi`. A sun's and a
    /// placed light's scale is irradiance on a surface facing it, in both.
    pub fn page_light(&self, sky_gain: f32) -> PageLight {
        let units = |v: &[V3], gain: f32| -> Vec<V3> { v.iter().map(|c| c.map(|x| x * gain * PAGE_UNIT)).collect() };
        let radiance = 1.0 / std::f32::consts::PI;
        PageLight {
            sky: units(&self.sky, sky_gain * radiance),
            surfels: units(&self.surfels, radiance),
            suns: units(&self.suns, 1.0),
            glows: units(&self.glows, radiance),
            lights: units(&self.lights, 1.0),
            transfer: if self.transfer_gamma { Transfer::Gamma22 } else { Transfer::Linear },
        }
    }

    /// Each receiver's fill in page units, times the recipe's `fill`
    /// (gpu-lightmaps.md, "Units"). The fill is light on the receiver, as
    /// its retail value is and as a texel's `ambient` is: over 255 alone,
    /// with no `pi`.
    pub fn page_fill(&self, gain: f32) -> Vec<V3> {
        self.fill.iter().map(|c| c.map(|x| x * gain * PAGE_UNIT)).collect()
    }
}

/// A retail page's stored value of 255 as 1: the unit of a Halo 2
/// bundle's light, which the layer-3 arm draws where the page's sample,
/// 0 to 1, was.
pub const PAGE_UNIT: f32 = 1.0 / 255.0;

/// A [`Baseline`]'s light in page units ([`Baseline::page_light`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PageLight {
    pub sky: Vec<V3>,
    pub surfels: Vec<V3>,
    pub suns: Vec<V3>,
    pub glows: Vec<V3>,
    /// Each placed light definition's strength (`Baseline::lights`).
    pub lights: Vec<V3>,
    pub transfer: Transfer,
}

/// The fitted radiance of sky `sky` along `dir`: that of the sky sender
/// whose direction is nearest it (`Transport::sky_dirs`), the bin a ray
/// that left the level was sent to. Dark for a sky with no stored bins.
pub fn sky_radiance(sky_dirs: &[V3], baseline_sky: &[V3], sky: u32, dir: V3) -> V3 {
    let bins = sky_dirs.len();
    let best = (0..bins).max_by(|&x, &y| {
        crate::dot(dir, sky_dirs[x])
            .total_cmp(&crate::dot(dir, sky_dirs[y]))
            .then(y.cmp(&x))
    });
    best.and_then(|b| baseline_sky.get(sky as usize * bins + b).copied())
        .unwrap_or([0.0; 3])
}

pub fn write(key: &Key, t: &Transport, b: &Baseline) -> Vec<u8> {
    // The size up front: the file is 100 MB and more, and a vector grown by
    // doubling copies it a dozen times.
    let size = 4 * (t.surfel_links.offsets.len()
        + t.surfel_links.packed.len()
        + t.receiver_links.offsets.len()
        + t.receiver_links.packed.len()
        + t.probe_links.offsets.len()
        + t.probe_links.packed.len())
        + 4 * t.probe_dirs.len()
        + 80 * t.surfels.len()
        + 56 * t.receivers.len()
        + 48 * t.probes.len()
        + 12 * (b.surfels.len() + b.receivers.len() + b.fill.len())
        + 108 * b.probes.len()
        + (1 << 16);
    let mut w = Writer(Vec::with_capacity(size));
    w.0.extend_from_slice(MAGIC);
    w.u32(VERSION);
    w.str(&key.map);
    w.u32(key.map_checksum);
    w.u32(key.bsp);
    w.u32(key.structure_checksum);
    w.u32(t.skies);
    w.0.extend_from_slice(&t.cell.to_le_bytes());
    w.u32(t.sky_dirs.len() as u32);
    t.sky_dirs.iter().for_each(|d| w.v3(*d));
    w.u32(t.surfels.len() as u32);
    for s in &t.surfels {
        w.v3(s.position);
        w.v3(s.normal);
        w.f32(s.area);
        w.v3(s.albedo);
        w.v3(s.emission);
        w.u32(s.glow.unwrap_or(u32::MAX));
        w.u32(s.cluster);
        w.0.push(s.cell.facing);
        s.cell.at.iter().for_each(|&x| w.u32(x as u32));
    }
    w.links(&t.surfel_links);
    w.u32(t.receivers.len() as u32);
    for r in &t.receivers {
        w.v3(r.position);
        w.v3(r.normal);
        w.v3(r.geometric);
        w.u32(r.cluster);
        w.u32(r.chart);
        match r.at {
            At::Texel { page, x, y } => {
                w.0.push(0);
                w.u32(page);
                w.u32(u32::from(x) | u32::from(y) << 16);
            }
            At::Vertex { run, index } => {
                w.0.push(1);
                w.u32(run);
                w.u32(index);
            }
        }
    }
    w.links(&t.receiver_links);
    w.u32(t.probes.len() as u32);
    for p in &t.probes {
        w.v3(p.position);
        w.u32(p.cluster);
        p.distance.iter().for_each(|&d| w.f32(d));
    }
    w.links(&t.probe_links);
    t.probe_dirs.iter().for_each(|d| {
        d.iter()
            .for_each(|&x| w.0.extend_from_slice(&x.to_le_bytes()))
    });
    w.u32(t.footprints.len() as u32);
    for f in &t.footprints {
        w.u32(f.light);
        w.u32(f.entries.len() as u32);
        for &(s, v) in &f.entries {
            w.u32(s);
            w.f32(v);
        }
    }
    for n in t.back_by_origin {
        w.0.extend_from_slice(&n.to_le_bytes());
    }
    w.0.extend_from_slice(&t.lost_rays.to_le_bytes());
    w.0.push(u8::from(b.transfer_gamma));
    w.u32(b.surfels.len() as u32);
    b.surfels.iter().for_each(|v| w.v3(*v));
    w.u32(b.receivers.len() as u32);
    b.receivers.iter().for_each(|v| w.v3(*v));
    w.u32(b.probes.len() as u32);
    b.probes
        .iter()
        .for_each(|p| p.iter().for_each(|v| w.v3(*v)));
    w.u32(b.sky.len() as u32);
    b.sky.iter().for_each(|v| w.v3(*v));
    w.u32(b.suns.len() as u32);
    b.suns.iter().for_each(|v| w.v3(*v));
    w.u32(b.glows.len() as u32);
    b.glows.iter().for_each(|v| w.v3(*v));
    w.f32(b.gain);
    w.u32(b.fill.len() as u32);
    b.fill.iter().for_each(|v| w.v3(*v));
    w.u32(b.lights.len() as u32);
    b.lights.iter().for_each(|v| w.v3(*v));
    w.0
}

/// The cache's key, transport and fitted baseline; the baseline is `None`
/// for a cache of an older layout whose trace still reads
/// ([`TRACE_SINCE`]): the fit runs again on its transport.
pub fn read(bytes: &[u8]) -> Result<(Key, Transport, Option<Baseline>)> {
    let mut r = Reader { b: bytes, at: 0 };
    ensure!(r.take(4)? == MAGIC, "not a live GI transport cache");
    let version = r.u32()?;
    ensure!(
        (TRACE_SINCE..=VERSION).contains(&version),
        "transport cache version {version}, this build reads {TRACE_SINCE} to {VERSION}: bake it again"
    );
    let key = Key {
        map: r.str()?,
        map_checksum: r.u32()?,
        bsp: r.u32()?,
        structure_checksum: r.u32()?,
    };
    let skies = r.u32()?;
    let cell = r.f32()?;
    let sky_dirs = r.many(|r| r.v3())?;
    let surfels = r.many(|r| {
        let (position, normal, area, albedo, emission) =
            (r.v3()?, r.v3()?, r.f32()?, r.v3()?, r.v3()?);
        let glow = Some(r.u32()?).filter(|&g| g != u32::MAX);
        let cluster = r.u32()?;
        let facing = r.take(1)?[0];
        let at = [r.u32()? as i32, r.u32()? as i32, r.u32()? as i32];
        Ok(Surfel {
            position,
            normal,
            area,
            albedo,
            emission,
            glow,
            cluster,
            cell: Cell {
                cluster,
                facing,
                at,
            },
        })
    })?;
    let surfel_links = r.links()?;
    let receivers = r.many(|r| {
        let (position, normal, geometric, cluster, chart) =
            (r.v3()?, r.v3()?, r.v3()?, r.u32()?, r.u32()?);
        let at = match r.take(1)?[0] {
            0 => {
                let page = r.u32()?;
                let xy = r.u32()?;
                At::Texel {
                    page,
                    x: xy as u16,
                    y: (xy >> 16) as u16,
                }
            }
            1 => At::Vertex {
                run: r.u32()?,
                index: r.u32()?,
            },
            k => bail!("unknown receiver kind {k}"),
        };
        Ok(Receiver {
            position,
            normal,
            geometric,
            cluster,
            chart,
            at,
        })
    })?;
    let receiver_links = r.links()?;
    let probes = r.many(|r| {
        let (position, cluster) = (r.v3()?, r.u32()?);
        let mut distance = [0.0; 16];
        for d in &mut distance {
            *d = r.f32()?;
        }
        Ok(Probe {
            position,
            cluster,
            distance,
        })
    })?;
    let probe_links = r.links()?;
    let probe_dirs = (0..probe_links.packed.len())
        .map(|_| {
            let b = r.take(4)?;
            Ok([
                i16::from_le_bytes([b[0], b[1]]),
                i16::from_le_bytes([b[2], b[3]]),
            ])
        })
        .collect::<Result<Vec<_>>>()?;
    let footprints = r.many(|r| {
        let light = r.u32()?;
        let entries = r.many(|r| Ok((r.u32()?, r.f32()?)))?;
        Ok(Footprint { light, entries })
    })?;
    let mut back_by_origin = [0u64; 3];
    for n in &mut back_by_origin {
        *n = u64::from_le_bytes(r.take(8)?.try_into()?);
    }
    let back_rays = back_by_origin.iter().sum();
    let lost_rays = u64::from_le_bytes(r.take(8)?.try_into()?);
    let transfer_gamma = r.take(1)?[0] != 0;
    let baseline = Baseline {
        transfer_gamma,
        surfels: r.many(|r| r.v3())?,
        receivers: r.many(|r| r.v3())?,
        probes: r.many(|r| {
            let mut p = [[0.0; 3]; 9];
            for v in &mut p {
                *v = r.v3()?;
            }
            Ok(p)
        })?,
        sky: r.many(|r| r.v3())?,
        ..Baseline::default()
    };
    let suns = r.many(|r| r.v3())?;
    let glows = r.many(|r| r.v3())?;
    let gain = r.f32()?;
    let fill = r.many(|r| r.v3())?;
    // Every readable version has the lights; one before [`VERSION`] has
    // them from a fit this build does not make.
    let lights = r.many(|r| r.v3())?;
    let baseline = (version == VERSION).then_some(Baseline {
        suns,
        glows,
        gain,
        fill,
        lights,
        ..baseline
    });
    ensure!(
        r.at == bytes.len(),
        "{} trailing bytes in the transport cache",
        bytes.len() - r.at
    );
    let t = Transport {
        surfels,
        surfel_links,
        receivers,
        receiver_links,
        probes,
        probe_links,
        probe_dirs,
        skies,
        sky_dirs,
        footprints,
        back_rays,
        back_by_origin,
        lost_rays,
        cell,
    };
    ensure!(
        t.surfel_links.len() == t.surfels.len()
            && t.receiver_links.len() == t.receivers.len()
            && t.probe_links.len() == t.probes.len(),
        "link rows disagree with their points"
    );
    ensure!(
        t.surfel_links
            .packed
            .iter()
            .chain(&t.receiver_links.packed)
            .chain(&t.probe_links.packed)
            .all(|&l| super::transport::sender(l) < t.senders()),
        "a link names a sender outside the cache"
    );
    Ok((key, t, baseline))
}

struct Writer(Vec<u8>);
impl Writer {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn v3(&mut self, v: V3) {
        v.iter().for_each(|&x| self.f32(x));
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
    }
    fn links(&mut self, l: &Links) {
        self.0.reserve(4 * (l.offsets.len() + l.packed.len()) + 8);
        self.u32(l.offsets.len() as u32);
        l.offsets.iter().for_each(|&o| self.u32(o));
        self.u32(l.packed.len() as u32);
        l.packed.iter().for_each(|&p| self.u32(p));
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self
            .b
            .get(self.at..self.at + n)
            .context("transport cache is truncated")?;
        self.at += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn v3(&mut self) -> Result<V3> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    fn str(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8(self.take(n)?.to_vec())?)
    }
    fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let n = self.u32()? as usize;
        ensure!(n <= self.b.len(), "transport cache count {n} is impossible");
        (0..n).map(|_| f(self)).collect()
    }
    fn links(&mut self) -> Result<Links> {
        let offsets = self.many(|r| r.u32())?;
        let packed = self.many(|r| r.u32())?;
        ensure!(
            offsets.first() == Some(&0)
                && offsets.windows(2).all(|w| w[0] <= w[1])
                && offsets.last().is_some_and(|&l| l as usize == packed.len()),
            "malformed link rows"
        );
        Ok(Links { offsets, packed })
    }
}
