//! Incursion's built ground and quick instances have no BSP light lists.
//! Read the local player's live lamp once per frame, even outside the flood.
use engine::render::light;
use guest_layout::{
    GuestMemory,
    datum::DatumArray,
    view::{objects, players},
};
use native_render::model_gpu::Lamp;

/// The approach remains observable even with the lights switched off.
pub(super) fn player(m: &dyn GuestMemory) -> Option<(f32, Option<Lamp>)> {
    let players = players::array(m).ok()??;
    let (_, player) = players
        .live(m, 16)
        .ok()?
        .into_iter()
        .find(|(_, p)| p.listed(m).ok() == Some(true) && p.local_user(m).ok() == Some(0))?;
    let (kind, body) = objects::get(m, player.unit(m).ok()??).ok()??;
    if kind != 0 || body.damage_flags(m).ok()? & guest_layout::object::DEPLETED != 0 {
        return None;
    }
    if let Some(parent) = body.parent(m).ok()? {
        let (_, vehicle) = objects::get(m, parent).ok()??;
        return Some((vehicle.position(m).ok()?[0], headlights(m, parent.raw())));
    }
    // UnitPart::LIGHT_LEVEL, relative to the body (0x12c + 0x138).
    // This includes the simulation's timer and both power ramps.
    let pos = body.position(m).ok()?;
    let light = body.addr.checked_add(0x264)
        .and_then(|at| m.f32(at).ok())
        .and_then(|power| flashlight(pos, power));
    Some((pos[0], light))
}

fn flashlight(origin: [f32; 3], power: f32) -> Option<Lamp> {
    // Ick flashlight_1p, the same cone on Incursion and Coagulation.
    (power.is_finite() && power > 0.0).then(|| Lamp {
        origin,
        axis: None,
        colour: [0.717647, 0.741176, 0.909804].map(|c| c * power.min(1.0)),
        half_angle: 25.0_f32.to_radians(),
        falloff: 2.0,
        cutoff: 6.0,
    })
}

fn headlights(m: &dyn GuestMemory, parent: u32) -> Option<Lamp> {
    let lamp = sim_bridge::tag_names::datum_of(
        r"objects\vehicles\warthog\attachments\warthog_headlights",
        *b"ligh",
    )?;
    let array = DatumArray::at(m.u32(light::ARRAY_POINTER).ok()?);
    let header = array.header(m).ok()?;
    if !header.valid
        || header.element_size != light::RECORD_SIZE as i32
        || header.maximum_count != light::MAXIMUM_COUNT
        || header.high_water > header.maximum_count
    {
        return None;
    }
    // A view's ranked list can be empty over new terrain. Look only for
    // the mounted vehicle's own projected lamp in the live light pool.
    let mut start = 0;
    while let Some(i) = array.next_index(m, start).ok()? {
        start = i + 1;
        let addr = array.element_addr(m, i).ok()?;
        if m.u32(addr.checked_add(light::layout::DEFINITION as u32)?)
            .ok()?
            != lamp
            || m.u32(addr.checked_add(light::layout::PARENT_OBJECT as u32)?)
                .ok()?
                != parent
        {
            continue;
        }
        let mut bytes = [0; light::RECORD_SIZE];
        m.read(addr, &mut bytes).ok()?;
        let record = light::LightRecord::parse(&bytes);
        record.check().ok()?;
        if !record.intensity.is_finite()
            || record.intensity <= 0.0
            || record.forward.iter().map(|x| x * x).sum::<f32>() < 0.001
        {
            continue;
        }
        return Some(Lamp {
            origin: record.position,
            axis: Some(record.forward),
            colour: [0.811765, 0.815686, 0.960784].map(|c| c * record.intensity),
            half_angle: 32.5_f32.to_radians(),
            falloff: 3.0,
            cutoff: 6.0,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flashlight_follows_the_unit_ramp() {
        for p in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            assert!(flashlight([0.0; 3], p).is_none());
        }
        let full = flashlight([0.0; 3], 1.0).unwrap();
        let half = flashlight([0.0; 3], 0.5).unwrap();
        assert_eq!(half.colour, full.colour.map(|v| v * 0.5));
        assert_eq!(half.axis, None);
        assert_eq!((half.falloff, half.cutoff), (2.0, 6.0));
    }
}
