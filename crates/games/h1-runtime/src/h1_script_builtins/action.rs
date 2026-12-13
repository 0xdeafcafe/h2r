//! Feed the mapped action/reload button to Halo 2's script action test.

use engine::hs_actions::{ACTION, LATCHED, PLAYER_CONTROL, UNTIL_RELEASE};
use guest_layout::points;
use hooks::Builder;
use runtime::{Guest, GuestFault};

use super::converted_campaign;

const INTERACTION: u32 = 0x20;
const BUTTON_DOWN: u8 = 1;
const SCRIPT_HANDLED: u8 = 8;

fn sample(m: &mut Guest, packet: u32) -> Result<(), GuestFault> {
    let buttons = m.u8(packet + INTERACTION)?;
    if buttons & BUTTON_DOWN == 0 || !converted_campaign(m) {
        return Ok(());
    }
    let control = m.u32(PLAYER_CONTROL)?;
    // The retail evaluator (488) reads this sticky bit even on its first
    // call, before it has claimed the button. Only the reset (479) clears it.
    let flags = m.u32(control + LATCHED)?;
    m.set_u32(control + LATCHED, flags | ACTION)?;
    // Native submit tests bit 2, but leaves the mapped button in bit 0.
    // Bit 3 says it consumed a claim (including the last packet after
    // reset). Keep that claim alive while X is down and withhold X from
    // normal interaction. Submit clears the claim on the first neutral
    // packet. Its other flags, including the second hand, stay intact.
    if buttons & SCRIPT_HANDLED != 0 {
        let held = m.u32(control + UNTIL_RELEASE)?;
        m.set_u32(control + UNTIL_RELEASE, held | ACTION)?;
        m.set_u8(packet + INTERACTION, buttons & !BUTTON_DOWN)?;
    }
    Ok(())
}

pub(super) fn install(b: &mut Builder) {
    // sim_seats::look calls Leaf::Submit inline, bypassing a hook on
    // 0x187b30. Both paths return the packet in ECX before the action
    // builder consumes it at 0x186b1b.
    b.raw()
        .after(
            &points::PLAYER_CONTROL_UPDATE,
            "sample the mapped Halo 1 action button",
            |c| sample(&mut c.ctx.memory(), c.cpu.ecx),
        )
        .after_feature(crate::aim_assist::FEATURE)
        .context_only();
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::hs_actions::CAPTURE;
    use runtime::guest::Permissions;

    #[test]
    fn action_samples_the_live_control_update_after_native_submit() {
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry
            .add(&crate::h1_script_builtins::ScriptBuiltins::default())
            .unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let chain = &plan.chains[&points::PLAYER_CONTROL_UPDATE.base];
        assert!(chain.after.iter().any(|hook| {
            hook.feature == "h1-script-builtins"
                && hook.after_features.contains(&crate::aim_assist::FEATURE)
        }));
        assert!(
            !plan
                .chains
                .contains_key(&points::PLAYER_ACTION_TEST_UPDATE.base)
        );
    }

    #[test]
    fn action_is_latched_before_poll_and_consumed_through_release() {
        let mut m = Guest::new();
        let control = 0x10000;
        let packet = 0x11000;
        for address in [
            control,
            packet,
            PLAYER_CONTROL,
            crate::health::CACHE_MAP_NAME,
        ] {
            m.map_zeroed(address & !0xfff, 0x1000, Permissions::RW)
                .unwrap();
        }
        m.set_u32(PLAYER_CONTROL, control).unwrap();
        m.write_bytes(crate::health::CACHE_MAP_NAME, b"a10\0", 1)
            .unwrap();
        m.set_u32(control + LATCHED, 0x400).unwrap();

        // The hold threshold alone isn't a press. A tap survives the next
        // neutral packet, and ordinary interaction still receives the tap.
        for (buttons, expected) in [(0x12, 0x400), (0x11, 0x401), (0x10, 0x401)] {
            m.set_u8(packet + INTERACTION, buttons).unwrap();
            sample(&mut m, packet).unwrap();
            assert_eq!(m.u32(control + LATCHED).unwrap(), expected);
            assert_eq!(m.u8(packet + INTERACTION).unwrap(), buttons);
        }

        // Native submit marks the claimed press handled and clears the
        // threshold. On reset it drops the claim because bit 2 was zero.
        for (capture, held, buttons, expected, carry) in [
            (1, 1, 0x19, 0x18, 1),
            (0, 0, 0x19, 0x18, 1),
            (0, 0, 0x18, 0x18, 0),
            (0, 0, 0x11, 0x11, 0),
        ] {
            m.set_u32(control + LATCHED, 0x400).unwrap();
            m.set_u32(control + CAPTURE, capture).unwrap();
            m.set_u32(control + UNTIL_RELEASE, held | 0x80).unwrap();
            m.set_u8(packet + INTERACTION, buttons).unwrap();
            sample(&mut m, packet).unwrap();
            assert_eq!(m.u8(packet + INTERACTION).unwrap(), expected);
            assert_eq!(m.u32(control + UNTIL_RELEASE).unwrap(), carry | 0x80);
            assert_eq!(
                m.u32(control + LATCHED).unwrap(),
                0x400 | u32::from(buttons & BUTTON_DOWN)
            );
        }

        m.write_bytes(crate::health::CACHE_MAP_NAME, b"retail\0", 1)
            .unwrap();
        m.set_u8(packet + INTERACTION, 0x19).unwrap();
        m.set_u32(control + CAPTURE, ACTION).unwrap();
        m.set_u32(control + LATCHED, 0).unwrap();
        sample(&mut m, packet).unwrap();
        assert_eq!(m.u32(control + LATCHED).unwrap(), 0);
        assert_eq!(m.u8(packet + INTERACTION).unwrap(), 0x19);
    }
}
