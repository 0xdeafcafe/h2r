//! Publish the local retail profile and use the returned look in the
//! Friends player's retail table cell. See docs/live/live-api-social.md.

use std::sync::Arc;

use guest_layout::{
    GuestMemory,
    points::{self, Point, Sig},
};
use hooks::{BuildError, Builder, Feature, Flow, Manifest};
use live_proto::{PlayerLook, Xuid};
use live_telemetry::layout;

const DOC: &str = "docs/live/live-api-social.md";
/// Call to the player table binder in the Friends row update (0x2b2ed4).
/// EAX points to the 0x74-byte cell, [EBP+0x7c] to the friend row.
const FRIEND_CELL_BIND: Point = Point::new("LIVE_FRIEND_CELL_BIND", 0x002b_37ee, Sig::Site, DOC);
const ROW_XUID: u32 = 4;
const CELL_LOOK: u32 = 0x48;

pub struct Appearance(pub Arc<live_hle::Hle>);

fn profile(m: &dyn GuestMemory, controller: u32) -> Option<(Xuid, PlayerLook)> {
    let slot = layout::PLAYER_SLOTS + controller * layout::PLAYER_SLOT_SIZE;
    let flags = m.u32(slot + layout::PLAYER_SLOT_FLAGS).ok()?;
    // 0x10 is a loaded profile; 0x20 is an active Live sign-in.
    if flags & 0x30 != 0x30 {
        return None;
    }
    // The XONLINE_USER copied by 0x18fee9. Guest accounts share the
    // subscription's XUID but carry a guest number in the low two flag bits.
    let account = slot + 0x470;
    let mut user = [0; 8];
    m.read(account, &mut user).ok()?;
    let user = Xuid(u64::from_le_bytes(user));
    if user.0 == 0 || m.u32(account + 8).ok()? & 3 != 0 {
        return None;
    }
    let mut look = [0; 8];
    m.read(
        slot + layout::PLAYER_SLOT_PROFILE + layout::PROFILE_APPEARANCE,
        &mut look,
    )
    .ok()?;
    Some((user, PlayerLook::from_bytes(look)?))
}

impl Feature for Appearance {
    fn manifest(&self) -> Manifest {
        Manifest::new("live-appearance", "Live player appearance").doc(DOC)
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.raw().observe_before(
            &points::UI_SYNC_NETWORK_SCREEN,
            "publish Live profile appearance",
            {
                let live = self.0.clone();
                move |o| {
                    let m = o.guest();
                    live.sync_player_looks(std::array::from_fn(|i| profile(&*m, i as u32)));
                }
            },
        );
        b.raw()
            .before(&FRIEND_CELL_BIND, "show the friend's profile appearance", {
                let live = self.0.clone();
                move |c| {
                    let mut m = c.ctx.memory();
                    let friend = m.u32(c.cpu.ebp + 0x7c)?;
                    let mut user = [0; 8];
                    m.read(friend + ROW_XUID, &mut user)?;
                    let user = Xuid(u64::from_le_bytes(user));
                    if let Some(look) = live.friend_look(user) {
                        // The binder uses flag 2 and reads a 16-byte profile
                        // block at +0x48. Retail has already set the flag.
                        let mut block = [0; 16];
                        block[..8].copy_from_slice(&look.bytes());
                        m.write(c.cpu.eax + CELL_LOOK, &block)?;
                    }
                    Ok(Flow::Continue)
                }
            })
            .context_only();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn only_the_signed_in_accounts_own_profile_is_published() {
        let mut m = FakeGuest::new();
        let slot = layout::PLAYER_SLOTS;
        let account = slot + 0x470;
        let look = [0, 2, 4, 17, 1, 63, 31, 2];
        m.map(slot & !0xfff, 0x2000)
            .put(account, &7u64.to_le_bytes())
            .put(
                slot + layout::PLAYER_SLOT_PROFILE + layout::PROFILE_APPEARANCE,
                &look,
            )
            .put_u32(slot, 0x10);
        assert_eq!(profile(&m, 0), None);
        m.put_u32(slot, 0x30);
        assert_eq!(
            profile(&m, 0),
            Some((Xuid(7), PlayerLook::from_bytes(look).unwrap()))
        );
        m.put_u32(account + 8, 1);
        assert_eq!(profile(&m, 0), None);
    }
}
