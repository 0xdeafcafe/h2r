//! Scenario light placements for the offline comparison. The sphere's fitted
//! coefficient includes the source colour and intensity in lightmap units.
use anyhow::{Context, Result, bail, ensure};
use assets::ResourceFiles;
use light_bake::{Cone, Gel, cross, dot, unit};
use map::{FourCC, Map, TagId};
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;
use tags::{DecodedTag, PixelFormat, TagData, TextureKind};
use tags::effects::{
    self, Ctx, Rec,
    light::{Light, LightKind},
};

#[derive(Clone, Debug)]
pub(in crate::lighting) struct PlacedLamp {
    pub name: String,
    pub position: [f32; 3],
    /// Reach in world units: a sphere's radius, a frustum's cutoff. The
    /// emitting point itself has zero area.
    pub radius: f32,
    /// A frustum's volume; `None` for a sphere.
    pub cone: Option<Cone>,
}

impl PlacedLamp {
    pub fn load<R: Read + Seek>(map: &mut Map<R>, index: usize, bsp: usize) -> Result<Self> {
        let scenario = map
            .scenario()
            .and_then(|tag| tag.location)
            .context("scenario has no local payload")?;
        let placement = Placement::read(&mut Ctx::new(map), scenario.address, index, bsp)?;
        let (lamp, gel) = placement.resolve(map).with_context(|| format!("placed:{index}"))?;
        ensure!(
            gel.is_none() || lamp.cone.is_none(),
            "placed:{index}: {} has a textured light gel, which the offline comparison does not model",
            lamp.name
        );
        Ok(lamp)
    }

    /// Receiver-to-lamp unit vector, exclusive ray distance, and strength at
    /// that distance. A sphere's linear attenuation and a frustum's fade
    /// ([`Cone::profile`]) are reconstruction hypotheses; the fit decides
    /// whether a level has evidence for them. At the emitter itself the
    /// direction is undefined and the sample contributes zero.
    pub fn sample(&self, receiver: [f32; 3]) -> Option<([f32; 3], f32, f32)> {
        let delta: [f32; 3] = std::array::from_fn(|i| self.position[i] - receiver[i]);
        let distance = delta[0].hypot(delta[1]).hypot(delta[2]);
        if !(distance > 0.0) {
            return None;
        }
        let gain = match &self.cone {
            None => (distance < self.radius).then(|| 1.0 - distance / self.radius)?,
            Some(cone) => cone.profile(delta.map(|d| -d))?,
        };
        Some((delta.map(|d| d / distance), distance, gain))
    }
}

/// Give the baker the same placement IDs and eligibility decisions as the solver.
pub(in crate::lighting) fn list<R: Read + Seek>(map: &mut Map<R>, bsp: usize) -> Result<()> {
    let pairs = tags::lighting::bsp_lightmaps(map)?;
    ensure!(bsp < pairs.len(), "BSP {bsp} outside {} scenario BSPs", pairs.len());
    let address = map.scenario().and_then(|s| s.location).context("missing scenario")?.address;
    let mut ctx = Ctx::new(map);
    let head = ctx.mem.read(address, 0xf8)?;
    let rows = ctx.block(Rec(&head).block(0xe8), 0x6c)?;
    let palette = ctx.block(Rec(&head).block(0xf0), 0x28)?;
    let mut eligible = 0;
    for (index, row) in rows.iter().enumerate() {
        let result = Placement::decode(row, &palette, index, bsp)
            .and_then(|p| p.resolve(map))
            .and_then(|(lamp, gel)| {
                ensure!(
                    gel.is_none() || lamp.cone.is_none(),
                    "{} has a textured light gel, which the offline comparison does not model",
                    lamp.name
                );
                Ok(lamp)
            });
        match result {
            Ok(lamp) => {
                let shape = if lamp.cone.is_some() { "frustum cutoff" } else { "radius" };
                println!("placed:{index}  position {:?}  {shape} {:.3}  {}", lamp.position, lamp.radius, lamp.name);
                eligible += 1;
            }
            Err(why) => println!("refused placed:{index}  {why:#}"),
        }
    }
    ensure!(eligible > 0, "no eligible placed sphere in BSP {bsp}");
    Ok(())
}

/// A placed sphere the bake may have counted, for live GI's sources.
pub(in crate::lighting) struct BakedLamp {
    pub definition: TagId,
    /// The definition's colour: its diffuse colour at the upper intensity
    /// bound (`ligh +0x64`, [`Light::colour`]). A placement has no colour
    /// of its own (`scnr +0xe8`, 0x6c bytes: shape, target and lightmap
    /// fields, no colour), so a Coagulation base lamp is red or blue by
    /// which definition its palette slot (`+0`, into `scnr +0xf0`) names.
    pub colour: [f32; 3],
    pub name: String,
    pub position: [f32; 3],
    pub radius: f32,
    pub cone: Option<Cone>,
}

/// The scenario's light placements in BSP `bsp`: how many there are, the
/// baked lamps among them (the split's eligibility), why each other one is
/// not, and what was approximated in a frustum's gel (once per bitmap).
pub(in crate::lighting) fn baked<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: usize,
) -> Result<(usize, Vec<BakedLamp>, Vec<String>, Vec<String>)> {
    let address = map.scenario().and_then(|s| s.location).context("missing scenario")?.address;
    let (rows, palette) = {
        let mut ctx = Ctx::new(map);
        let head = ctx.mem.read(address, 0xf8)?;
        let rows = ctx.block(Rec(&head).block(0xe8), 0x6c)?;
        let palette = ctx.block(Rec(&head).block(0xf0), 0x28)?;
        (rows, palette)
    };
    let (mut placed, mut lamps, mut refused, mut notes) = (0, Vec::new(), Vec::new(), Vec::new());
    let mut gels: HashMap<TagId, Option<Arc<Gel>>> = HashMap::new();
    let mut colours: HashMap<TagId, [f32; 3]> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if !super::placement_in_bsp(row, bsp)? {
            continue;
        }
        placed += 1;
        match Placement::decode(row, &palette, index, bsp).and_then(|p| Ok((p.definition, p.resolve(map)?))) {
            Ok((definition, (lamp, gel))) => {
                let colour = match colours.get(&definition) {
                    Some(&c) => c,
                    None => {
                        let light: Light = effects::read(map, definition)?;
                        *colours.entry(definition).or_insert(light.colour())
                    }
                };
                let mut cone = lamp.cone;
                if let (Some(cone), Some(id)) = (cone.as_mut(), gel) {
                    let loaded = match gels.entry(id) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => e.insert(load_gel(map, files, id, &mut notes)?),
                    };
                    cone.gel = loaded.clone();
                } else if cone.is_none() && gel.is_some() {
                    // A sphere's stage 3 is the attenuation volume, not the gel.
                    let note = format!("{}: a sphere light's gel is not sampled by retail's pass; ignored", lamp.name);
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
                lamps.push(BakedLamp {
                    definition,
                    colour,
                    name: lamp.name,
                    position: lamp.position,
                    radius: lamp.radius,
                    cone,
                });
            }
            Err(why) => refused.push(format!("placed:{index}: {why:#}")),
        }
    }
    Ok((placed, lamps, refused, notes))
}

/// The gels of the light tags the scenario's palette names, each read once
/// ([`load_gel`]; `None` lights flat), with what is approximated in `notes`.
pub(in crate::lighting) fn gels<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    notes: &mut Vec<String>,
) -> Result<HashMap<TagId, Option<Arc<Gel>>>> {
    let address = map.scenario().and_then(|s| s.location).context("missing scenario")?.address;
    let palette = {
        let mut ctx = Ctx::new(map);
        let head = ctx.mem.read(address, 0xf8)?;
        ctx.block(Rec(&head).block(0xf0), 0x28)?
    };
    let mut gels = HashMap::new();
    for entry in &palette {
        let light = Rec(entry).tag_ref(0);
        if light.is_null() || light.group != FourCC(*b"ligh") {
            continue;
        }
        let light: Light = match effects::read(map, light.id) {
            Ok(light) => light,
            Err(why) => {
                notes.push(format!("light {:#010x} does not read ({why:#}); its gel is not known", light.id.0));
                continue;
            }
        };
        if light.bitmap.is_null() || gels.contains_key(&light.bitmap.id) {
            continue;
        }
        let gel = load_gel(map, files, light.bitmap.id, notes)?;
        gels.insert(light.bitmap.id, gel);
    }
    Ok(gels)
}

/// Whether frame 0 of a gel bitmap of `frames` images can be read, logging
/// to `notes` by name what is approximated: an animated gel takes frame 0,
/// a palette image (no palette offline) or a non-2D one lights flat.
fn gel_decodes(name: &str, frames: usize, format: PixelFormat, kind: TextureKind, notes: &mut Vec<String>) -> bool {
    if frames > 1 {
        notes.push(format!("{name}: animated gel of {frames} frames; frame 0"));
    }
    if matches!(format, PixelFormat::P8 | PixelFormat::P8Bump) {
        notes.push(format!("{name}: P8 gel has no palette offline; lit flat at a mean of 1.0"));
        return false;
    }
    if kind != TextureKind::D2 {
        notes.push(format!("{name}: gel is not a 2D image; lit flat"));
        return false;
    }
    true
}

/// A gel bitmap as the bake multiplies it: image 0, level 0, texels as
/// stored over 255. A palette image has no palette offline, a non-2D one
/// no projection, so each is logged by name and lights flat (a mean of
/// 1.0, `None`); an animated gel (several images) takes frame 0, logged.
fn load_gel<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    id: TagId,
    notes: &mut Vec<String>,
) -> Result<Option<Arc<Gel>>> {
    let name = map.tag(id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| id.to_string());
    let TagData::Bitmap(bitmap) = DecodedTag::read(map, id)?.data else {
        notes.push(format!("{name}: gel is not a bitmap; lit flat"));
        return Ok(None);
    };
    let Some(frame) = bitmap.images.first() else {
        notes.push(format!("{name}: gel has no image; lit flat"));
        return Ok(None);
    };
    if !gel_decodes(&name, bitmap.images.len(), frame.format, frame.kind, notes) {
        return Ok(None);
    }
    let decoded = match assets::decode_image(frame, files) {
        Ok(decoded) => decoded,
        Err(why) => {
            notes.push(format!("{name}: gel does not decode ({why:#}); lit flat"));
            return Ok(None);
        }
    };
    let Some(level) = decoded
        .levels
        .iter()
        .filter(|l| l.face == 0 && l.depth == 1 && !l.rgba.is_empty())
        .min_by_key(|l| l.level)
    else {
        notes.push(format!("{name}: gel has no readable 2D level; lit flat"));
        return Ok(None);
    };
    let rgb = level
        .rgba
        .chunks_exact(4)
        .map(|px| std::array::from_fn(|k| f32::from(px[k]) / 255.0))
        .collect();
    let gel = Gel::new(level.width as usize, level.height as usize, rgb);
    if gel.is_none() {
        notes.push(format!("{name}: gel image size does not match its texels; lit flat"));
    }
    Ok(gel.map(Arc::new))
}

/// What a light definition says of the light's shape and its place in the
/// bake: of a `ligh` tag as the map holds it ([`Definition::of`]), or as an
/// editor has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Definition {
    pub kind: LightKind,
    /// `ligh +0xa4`: 0 drawn live only, 1 live and baked, 2 baked only.
    pub lightmap: u16,
    pub radius: f32,
    pub near_width: f32,
    pub height_stretch: f32,
    /// Radians.
    pub field_of_view: f32,
    pub falloff: f32,
    pub cutoff: f32,
}

impl Definition {
    pub fn of(light: &Light) -> Self {
        Self::of_record(&light.raw)
    }

    /// The same of a `ligh` record's bytes, [`tags::effects::light::LIGHT_SIZE`]
    /// of them.
    pub fn of_record(raw: &[u8]) -> Self {
        let r = Rec(raw);
        Self {
            kind: LightKind::from_raw(r.u16(4)),
            lightmap: r.u16(0xa4),
            radius: r.f32(0x18),
            near_width: r.f32(0x20),
            height_stretch: r.f32(0x24),
            field_of_view: r.f32(0x28),
            falloff: r.f32(0x2c),
            cutoff: r.f32(0x30),
        }
    }
}

pub(in crate::lighting) struct Placement {
    pub definition: TagId,
    position: [f32; 3],
    scale: f32,
    custom_geometry: bool,
    lightmap_mode: u16,
    /// Yaw, pitch and roll in radians (`+0x14`).
    rotation: [f32; 3],
    /// The placement's own shape type (`+0x3c`), used when `custom_geometry`.
    kind: u16,
    /// Target point (`+0x4c`); zero when unset.
    target: [f32; 3],
    /// Near width, height stretch, field of view, falloff and cutoff
    /// (`+0x58..+0x6c`), used when `custom_geometry`; a sphere's radius is
    /// the last.
    shape: [f32; 5],
}

impl Placement {
    // The Xbox placement and palette strides are recorded in
    // docs/formats/tags/effects.md. The Gen2 ScenarioLightBlock's common object
    // header and trailing light fields follow the TagTool Gen2 Scenario
    // schema. Its shape type, geometry flags and lightmap mode start at +3c,
    // +3e and +40. Retail reads the shape type from +3c and the shape fields
    // from +58..+6c when flag bit 0 is set (`engine::render::light_gather::
    // volume::pose`, `0x000c19f0`); the rotation at +14 is the object
    // common header's.
    fn read(ctx: &mut Ctx<'_>, address: u32, index: usize, bsp: usize) -> Result<Self> {
        let header = ctx.mem.read(address, 0xf8)?;
        let rows = ctx.block(Rec(&header).block(0xe8), 0x6c)?;
        let palette = ctx.block(Rec(&header).block(0xf0), 0x28)?;
        let row = rows.get(index).with_context(|| {
            format!("placed:{index} outside {} scenario light placements", rows.len())
        })?;
        Self::decode(row, &palette, index, bsp)
    }

    fn decode(row: &[u8], palette: &[Vec<u8>], index: usize, bsp: usize) -> Result<Self> {
        ensure!(super::placement_in_bsp(row, bsp)?, "placed:{index} does not belong to BSP {bsp}");
        let row = Rec(row);
        let slot = row.i16(0);
        let entry = usize::try_from(slot)
            .ok()
            .and_then(|i| palette.get(i))
            .with_context(|| format!("placed:{index} has invalid light palette index {slot}"))?;
        let reference = Rec(entry).tag_ref(0);
        ensure!(
            !reference.is_null() && reference.group == FourCC(*b"ligh"),
            "placed:{index} has no ligh reference in palette slot {slot}"
        );
        Self::of_row(reference.id, row.0)
    }

    /// The placement a scenario light row holds, of light `definition`.
    pub fn of_row(definition: TagId, row: &[u8]) -> Result<Self> {
        ensure!(row.len() >= 0x6c, "a light placement of {} bytes", row.len());
        let row = Rec(row);
        Ok(Self {
            definition,
            position: [row.f32(8), row.f32(12), row.f32(16)],
            scale: row.f32(0x20),
            custom_geometry: row.u16(0x3e) & 1 != 0,
            lightmap_mode: row.u16(0x40),
            rotation: [row.f32(0x14), row.f32(0x18), row.f32(0x1c)],
            kind: row.u16(0x3c),
            target: [row.f32(0x4c), row.f32(0x50), row.f32(0x54)],
            shape: std::array::from_fn(|i| row.f32(0x58 + 4 * i)),
        })
    }

    /// The lamp and the definition's gel bitmap, if it has one (the cone
    /// carries it once [`load_gel`] has read it).
    fn resolve<R: Read + Seek>(&self, map: &mut Map<R>) -> Result<(PlacedLamp, Option<TagId>)> {
        let tag = map.tag(self.definition)?;
        let name = tag.name.clone().unwrap_or_else(|| tag.id.to_string());
        let light: Light = effects::read(map, self.definition)
            .with_context(|| format!("{name}: reading the light definition"))?;
        let gel = (!light.bitmap.is_null()).then_some(light.bitmap.id);
        Ok((self.lamp(name, &Definition::of(&light))?, gel))
    }

    /// The placed light, when the bake takes it: a sphere or a frustum its
    /// lightmap setting leaves in the lightmaps.
    pub fn lamp(&self, name: String, light: &Definition) -> Result<PlacedLamp> {
        self.modelled(&name, light)?;
        match self.lightmap(light) {
            0 => bail!("{name} is authored as dynamic-only and has no baked lamp to split"),
            1 | 2 => {}
            other => bail!("{name} has unknown lightmap setting {other}"),
        }
        self.shape(name, light)
    }

    /// The light's kind. Flag bit 0 takes the shape type and fields from the
    /// placement (`0x000c19f0`); otherwise they are the definition's.
    pub fn light_kind(&self, light: &Definition) -> LightKind {
        if self.custom_geometry { LightKind::from_raw(self.kind) } else { light.kind }
    }

    /// Its lightmap setting, as [`Definition::lightmap`]: placement mode 0
    /// inherits the definition's; modes 1..3 specify it directly.
    pub fn lightmap(&self, light: &Definition) -> u16 {
        match self.lightmap_mode {
            0 => light.lightmap,
            override_mode => override_mode - 1,
        }
    }

    fn modelled(&self, name: &str, light: &Definition) -> Result<LightKind> {
        let kind = self.light_kind(light);
        ensure!(
            matches!(kind, LightKind::Sphere | LightKind::Frustum),
            "{name} is a {} light; the bake models spheres and frustums",
            kind.name()
        );
        Ok(kind)
    }

    /// The light's place and reach, whether or not the bake takes it.
    pub fn shape(&self, name: String, light: &Definition) -> Result<PlacedLamp> {
        let kind = self.modelled(&name, light)?;
        ensure!(
            self.position.iter().all(|x| x.is_finite()),
            "{name} has a non-finite placement position"
        );
        ensure!(
            self.scale.is_finite() && self.scale >= 0.0,
            "{name} has invalid placement scale {}",
            self.scale
        );
        let scale = if self.scale == 0.0 { 1.0 } else { self.scale };
        if kind == LightKind::Frustum {
            let [width, stretch, angle, falloff, cutoff] = if self.custom_geometry {
                self.shape
            } else {
                [
                    light.near_width,
                    light.height_stretch,
                    light.field_of_view,
                    light.falloff,
                    light.cutoff,
                ]
            };
            let cone = self
                .cone(width, stretch, angle, falloff * scale, cutoff * scale)
                .with_context(|| format!("{name} has an invalid frustum"))?;
            return Ok(PlacedLamp { name, position: self.position, radius: cone.cutoff, cone: Some(cone) });
        }
        // A custom sphere's radius is the placement's last shape field
        // (`0x000c19f0` reads `+0x68` as the near radius).
        let radius = if self.custom_geometry { self.shape[4] } else { light.radius } * scale;
        ensure!(
            radius.is_finite() && radius > 0.0,
            "{name} has invalid sphere range {radius}"
        );
        Ok(PlacedLamp { name, position: self.position, radius, cone: None })
    }

    /// The frustum retail poses (`0x000c1a80`): half angle `tan(angle / 2)`
    /// across `right` and that times the height stretch across `up`, a half
    /// extent of the near width (times the stretch for `up`) at the light,
    /// out to `cutoff`. `falloff` and `cutoff` are already scaled. The
    /// facing is the placement's forward (`geometry::rotation`), or the
    /// target point's direction when it lies ahead (`0x000c1a80`: the record's
    /// target, assumed to be this placement's, S).
    fn cone(&self, width: f32, stretch: f32, angle: f32, falloff: f32, cutoff: f32) -> Result<Cone> {
        let finite = [width, stretch, angle, falloff, cutoff].iter().all(|x| x.is_finite())
            && self.rotation.iter().chain(&self.target).all(|x| x.is_finite());
        ensure!(finite, "a non-finite field");
        ensure!(width >= 0.0 && stretch > 0.0, "width {width}, stretch {stretch}");
        ensure!(angle > 0.0 && angle < std::f32::consts::PI, "field of view {angle} radians");
        ensure!(cutoff > 0.0, "cutoff {cutoff}");
        let [forward, _, up] = scenario_edit::geometry::rotation(self.rotation);
        let ahead: [f32; 3] = std::array::from_fn(|i| self.target[i] - self.position[i]);
        let axis = if self.target != [0.0; 3] && dot(ahead, forward) > 1e-6 { ahead } else { forward };
        let axis = unit(axis).context("no facing")?;
        let hint: [f32; 3] = std::array::from_fn(|i| up[i] - axis[i] * dot(up, axis));
        let up = unit(hint)
            .or_else(|| {
                let other = if axis[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
                unit(std::array::from_fn(|i| other[i] - axis[i] * dot(other, axis)))
            })
            .context("no up")?;
        let slope = (angle * 0.5).tan();
        Ok(Cone {
            axis,
            right: cross(axis, up),
            up,
            slopes: [slope, slope * stretch],
            near_extent: [width, width * stretch],
            falloff: falloff.clamp(0.0, cutoff),
            cutoff,
            gel: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::effects::{EffectTag, SliceMemory, light::LIGHT_SIZE};

    fn light(radius: f32, mode: u16) -> Definition {
        let mut bytes = [0; LIGHT_SIZE];
        bytes[0x18..0x1c].copy_from_slice(&radius.to_le_bytes());
        bytes[0x7c..0x80].copy_from_slice(&u32::MAX.to_le_bytes()); // no gel
        bytes[0xa4..0xa6].copy_from_slice(&mode.to_le_bytes());
        let mut mem = SliceMemory::new(0x8000);
        let root = mem.push(&bytes);
        Definition::of(&Light::decode_at(&mut Ctx::new(&mut mem), root).unwrap())
    }

    #[test]
    fn placement_identity_transform_and_lightmap_override() {
        let mut mem = SliceMemory::new(0x4000);
        let mut rows = [0; 2 * 0x6c];
        let row = &mut rows[0x6c..];
        row[..2].copy_from_slice(&1_i16.to_le_bytes());
        for (axis, value) in [3.0_f32, -4.0, 5.0].into_iter().enumerate() {
            row[8 + 4 * axis..12 + 4 * axis].copy_from_slice(&value.to_le_bytes());
        }
        row[0x20..0x24].copy_from_slice(&2_f32.to_le_bytes());
        row[0x40..0x42].copy_from_slice(&3_u16.to_le_bytes()); // lightmaps only
        let at_rows = mem.push(&rows);
        let mut palette = [0; 0x50];
        palette[0x28..0x2c].copy_from_slice(&u32::from_be_bytes(*b"ligh").to_le_bytes());
        palette[0x2c..0x30].copy_from_slice(&17_u32.to_le_bytes());
        let at_palette = mem.push(&palette);
        let mut header = [0; 0xf8];
        for (offset, value) in [(0xe8, 2), (0xec, at_rows), (0xf0, 2), (0xf4, at_palette)] {
            header[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let address = mem.push(&header);
        let mut ctx = Ctx::new(&mut mem);
        let mut placement = Placement::read(&mut ctx, address, 1, 0).unwrap();
        assert_eq!(placement.definition, TagId(17));
        let mut def = light(4.0, 0); // the placement overrides dynamic-only
        let lamp = placement.lamp("fixture".into(), &def).unwrap();
        assert_eq!(lamp.position, [3., -4., 5.]);
        assert_eq!(lamp.radius, 8.0);
        assert!(Placement::read(&mut ctx, address, 2, 0).is_err());
        assert!(Placement::read(&mut ctx, address, 1, 1).is_err());
        placement.lightmap_mode = 0;
        assert!(placement.lamp("fixture".into(), &def).is_err());
        placement.lightmap_mode = 2;
        def.radius = 0.0;
        assert!(placement.lamp("fixture".into(), &def).is_err());
        def.kind = LightKind::Frustum;
        assert!(placement.lamp("fixture".into(), &def).is_err());
    }

    #[test]
    fn a_p8_gel_logs_by_name_and_lights_flat_and_an_animated_one_takes_frame_0() {
        let mut notes = Vec::new();
        assert!(!gel_decodes("fx\\gel_p8", 1, PixelFormat::P8, TextureKind::D2, &mut notes));
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("fx\\gel_p8") && notes[0].contains("P8") && notes[0].contains("flat"), "{notes:?}");
        notes.clear();
        assert!(gel_decodes("fx\\gel_anim", 4, PixelFormat::Argb8888, TextureKind::D2, &mut notes));
        assert!(notes[0].contains("4 frames") && notes[0].contains("frame 0"), "{notes:?}");
        // A lamp with no gel loaded (what a flat result gives) is lit as the plain cone.
        let lamp = placement().lamp("spot".into(), &spot_definition()).unwrap();
        assert!(lamp.cone.unwrap().gel.is_none());
    }

    #[test]
    fn rays_end_at_the_lamp_and_only_receivers_inside_its_sphere_get_direct_light() {
        let lamp = PlacedLamp {
            name: "fixture".into(),
            position: [0.0, 3.0, 4.0],
            radius: 10.0,
            cone: None,
        };
        let (direction, distance, gain) = lamp.sample([0.0; 3]).unwrap();
        assert_eq!(direction, [0.0, 0.6, 0.8]);
        assert_eq!((distance, gain), (5.0, 0.5));
        assert!(lamp.sample([0.0, 3.0, 14.0]).is_none());
        assert!(lamp.sample([0.0, 3.0, -20.0]).is_none());
        assert!(lamp.sample(lamp.position).is_none());
    }

    #[test]
    fn removing_one_red_fixture_preserves_the_blue_fill_and_other_room_light() {
        use super::super::solve::{Source, Vertex, split_vertices};

        // A red lamp three units over a floor. The first receiver is halfway
        // to the radius, the next is in shade and the last is across the room.
        let lamp = PlacedLamp {
            name: "red ceiling lamp".into(),
            position: [0.0, 0.0, 3.0],
            radius: 6.0,
            cone: None,
        };
        let floor = |x, retail| Vertex {
            position: [x, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            retail,
        };
        let receivers = [
            floor(0.0, [112, 20, 79]),
            floor(1.0, [12, 20, 79]),
            floor(10.0, [57, 35, 40]),
        ];
        // A strip halfway up the wall casts on receiver 1. A second roof
        // lies beyond the lamp and would falsely shade receiver 0 if rays
        // continued past the source.
        let visible = |origin: [f32; 3], dir: [f32; 3], max_t: f32| {
            let blocked = [(1.5, 0.4..0.7), (4.0, -0.1..0.1)]
                .iter()
                .any(|(z, strip)| {
                    let t = (z - origin[2]) / dir[2];
                    t > 0.0 && t < max_t && strip.contains(&(origin[0] + dir[0] * t))
                });
            [!blocked; 2]
        };
        let split = split_vertices(
            &receivers,
            &[],
            &Source::Placed(lamp),
            &visible,
            [200., 0., 0.],
            1,
        )
        .unwrap();
        let rgb = &split.texels;
        assert_eq!(rgb[0].lamp_off, [12, 20, 79]);
        assert_eq!(rgb[1].lamp_off, [12, 20, 79]);
        assert_eq!(rgb[2].lamp_off, [57, 35, 40]);
        for (sample, vertex) in rgb.iter().zip(receivers) {
            assert_eq!(sample.lamp_on, vertex.retail);
        }
    }

    fn placement() -> Placement {
        Placement {
            definition: TagId(1),
            position: [0.0, 0.0, 4.0],
            scale: 0.0,
            custom_geometry: false,
            lightmap_mode: 3,
            // Pitched straight down: forward is -z.
            rotation: [0.0, -std::f32::consts::FRAC_PI_2, 0.0],
            kind: 0,
            target: [0.0; 3],
            shape: [0.0; 5],
        }
    }

    /// A frustum definition: 90 degrees (radians in the cache), full to
    /// depth 2 and out to depth 6.
    fn spot_definition() -> Definition {
        let mut def = light(0.0, 3);
        def.kind = LightKind::Frustum;
        def.near_width = 0.0;
        def.height_stretch = 1.0;
        def.field_of_view = std::f32::consts::FRAC_PI_2;
        def.falloff = 2.0;
        def.cutoff = 6.0;
        def
    }

    #[test]
    fn a_spot_lights_a_texel_inside_its_cone_and_not_outside() {
        let lamp = placement().lamp("spot".into(), &spot_definition()).unwrap();
        assert!(lamp.cone.is_some());
        assert_eq!(lamp.radius, 6.0);
        // Straight below at depth 4: half way through the fade, ray to the lamp.
        let (direction, distance, gain) = lamp.sample([0.0, 0.0, 0.0]).unwrap();
        assert!((direction[2] - 1.0).abs() < 1e-5 && (distance, gain) == (4.0, 0.5));
        // 45 degrees is the cone's edge: 3.5 across at depth 4 is in, 4.5 out.
        assert!(lamp.sample([3.5, 0.0, 0.0]).is_some());
        assert!(lamp.sample([0.0, 3.5, 0.0]).is_some());
        assert!(lamp.sample([4.5, 0.0, 0.0]).is_none());
        assert!(lamp.sample([0.0, 4.5, 0.0]).is_none());
        // Behind the lamp and past its cutoff get nothing.
        assert!(lamp.sample([0.0, 0.0, 8.0]).is_none());
        assert!(lamp.sample([0.0, 0.0, -3.0]).is_none());
        // The placement's scale reaches the cutoff.
        let mut big = placement();
        big.scale = 2.0;
        let lamp = big.lamp("spot".into(), &spot_definition()).unwrap();
        assert_eq!(lamp.radius, 12.0);
        assert!(lamp.sample([0.0, 0.0, -3.0]).is_some());
    }

    #[test]
    fn a_target_point_ahead_turns_the_cone_and_one_behind_is_ignored() {
        let mut aimed = placement();
        aimed.rotation = [0.0; 3]; // forward is +x
        // The turned cone reaches (1, 5); the forward one would not.
        aimed.target = [10.0, 10.0, 4.0];
        let lamp = aimed.lamp("spot".into(), &spot_definition()).unwrap();
        assert!(lamp.sample([1.0, 5.0, 4.0]).is_some());
        aimed.target = [-10.0, 10.0, 4.0];
        let lamp = aimed.lamp("spot".into(), &spot_definition()).unwrap();
        assert!(lamp.sample([1.0, 5.0, 4.0]).is_none());
        assert!(lamp.sample([4.0, 0.0, 4.0]).is_some());
    }

    #[test]
    fn a_custom_placement_shape_replaces_the_definitions() {
        // A sphere definition made a 90 degree frustum by the placement.
        let mut custom = placement();
        custom.custom_geometry = true;
        custom.kind = 2;
        custom.shape = [0.0, 1.0, std::f32::consts::FRAC_PI_2, 2.0, 6.0];
        let lamp = custom.lamp("spot".into(), &light(5.0, 3)).unwrap();
        assert_eq!(lamp.radius, 6.0);
        assert!(lamp.sample([3.5, 0.0, 0.0]).is_some());
        assert!(lamp.sample([4.5, 0.0, 0.0]).is_none());
        // A frustum definition made a sphere: the last shape field is the radius.
        custom.kind = 0;
        custom.shape = [0.0, 0.0, 0.0, 0.0, 3.0];
        let lamp = custom.lamp("ball".into(), &spot_definition()).unwrap();
        assert!(lamp.cone.is_none() && lamp.radius == 3.0);
        assert!((lamp.sample([0.0, 0.0, 2.0]).unwrap().2 - 1.0 / 3.0).abs() < 1e-6);
        // A shape the bake does not model is refused by name, and a bad frustum too.
        custom.kind = 1;
        let why = custom.lamp("shaft".into(), &light(5.0, 3)).unwrap_err().to_string();
        assert!(why.contains("shaft") && why.contains("orthogonal"), "{why}");
        custom.kind = 2;
        custom.shape = [0.0, 1.0, 0.0, 2.0, 6.0];
        assert!(custom.lamp("spot".into(), &light(5.0, 3)).is_err());
    }
}
