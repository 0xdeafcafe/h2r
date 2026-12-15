//! The Warthog's lens and projected road light both consume the headlights
//! output. At night let driver_seat_power drive it directly. Never change
//! game_can_use_flashlights, which also governs unrelated units.
use guest_layout::GuestMemory;

// Ick tag.bytes, Incursion and Coagulation vehi.functions. The output is a
// map-local string, so only touch the exact authored Incursion function.
const DRIVER_POWER: u32 = 0x1100_059b;
const HEADLIGHTS: u32 = 0x0a00_0e1a;
const FLASHLIGHTS_ALLOWED: u32 = 0x1300_06bb;

fn dark(night: Option<f32>, active: bool) -> bool {
    night.is_some_and(|weight| weight >= if active { 0.35 } else { 0.55 })
}

fn switch(m: &mut dyn GuestMemory, vehicle: u32, on: bool) -> Option<()> {
    // obje.functions, stride 0x20. Reject other scales and custom functions.
    let count = m.u32(vehicle.checked_add(0x64)?).ok()?;
    let base = m.u32(vehicle.checked_add(0x68)?).ok()?;
    if base == 0 || count > 64 {
        return None;
    }
    let (from, to) = if on {
        (FLASHLIGHTS_ALLOWED, 0)
    } else {
        (0, FLASHLIGHTS_ALLOWED)
    };
    for i in 0..count {
        let row = base.checked_add(i * 0x20)?;
        let scale = row.checked_add(0x1c)?;
        if m.u32(row + 4).ok()? == DRIVER_POWER
            && m.u32(row + 8).ok()? == HEADLIGHTS
            && m.u32(scale).ok()? == from
        {
            return m.set_u32(scale, to).ok();
        }
    }
    None
}

#[cfg(feature = "gpu")]
pub(super) fn install(agent: &agent::Agent) {
    use guest_layout::{DatumHandle, tags::GroupTag, view::Tags};
    use native_render::{day_cycle, sun_live};
    let mut forced = None;
    agent.add_ticker("incursion.headlights", move |ctx| {
        if ctx.at.phase != super::Phase::Gameplay || !super::is_incursion(ctx.at.map.as_deref()) {
            return;
        }
        let epoch = ctx.edit_epoch();
        let night =
            sun_live::day_hours().map(|h| day_cycle::night_light(h, &day_cycle::world()).night);
        let active = forced.is_some_and(|(e, _)| e == epoch);
        let on = dark(night, active);
        if on == active {
            return;
        }
        let _ = ctx.with_guest(|m| {
            super::authority(m)?;
            let Some(id) =
                sim_bridge::tag_names::datum_of(r"objects\vehicles\warthog\warthog", *b"vehi")
            else {
                return Ok(());
            };
            if let Ok(Some(root)) = Tags.get(m, DatumHandle(id), GroupTag::from_chars(*b"vehi"))
                && root != 0
                && (on || forced == Some((epoch, id)))
                && switch(m, root, on).is_some()
            {
                forced = on.then_some((epoch, id));
            }
            Ok(())
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::FlatMemory;

    #[test]
    fn twilight_does_not_flicker_and_disabling_the_clock_restores_the_gate() {
        let mut active = false;
        for (weight, expected) in [
            (0., false),
            (0.45, false),
            (0.6, true),
            (0.45, true),
            (0.3, false),
        ] {
            active = dark(Some(weight), active);
            assert_eq!(active, expected);
        }
        assert!(!dark(None, true));
    }

    #[test]
    fn only_the_front_light_scale_changes_and_dawn_restores_every_byte() {
        let mut m = FlatMemory::new(0x1000, 0x200);
        m.set_u32(0x1064, 2).unwrap();
        m.set_u32(0x1068, 0x1100).unwrap();
        for row in [0x1100, 0x1120] {
            m.set_u32(row + 4, DRIVER_POWER).unwrap();
            m.set_u32(row + 0x1c, FLASHLIGHTS_ALLOWED).unwrap();
        }
        m.set_u32(0x1128, HEADLIGHTS).unwrap();
        let before = m.bytes.clone();
        switch(&mut m, 0x1000, true).unwrap();
        assert_eq!(m.u32(0x113c).unwrap(), 0);
        assert_eq!(m.u32(0x111c).unwrap(), FLASHLIGHTS_ALLOWED);
        switch(&mut m, 0x1000, false).unwrap();
        assert_eq!(m.bytes, before);
        m.set_u32(0x113c, 123).unwrap();
        assert!(switch(&mut m, 0x1000, true).is_none());
        assert_eq!(m.u32(0x113c).unwrap(), 123);
    }
}
