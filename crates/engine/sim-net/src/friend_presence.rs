//! Convert online presence into the platform's friend state bit set.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Presence(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FriendState(pub u32);

impl From<Presence> for FriendState {
    fn from(Presence(bits): Presence) -> Self {
        // Either source of the high state bit suffices. Other presence
        // attributes without a friend-state equivalent are discarded.
        const MAPPING: [(u32, u32); 8] = [
            (0x001, 0x0000_0001),
            (0x008, 0x0000_0010),
            (0x410, 0x8000_0000),
            (0x020, 0x4000_0000),
            (0x004, 0x0000_0002),
            (0x080, 0x0800_0000),
            (0x100, 0x0400_0000),
            (0x002, 0x0000_0008),
        ];
        let mut state = 0;
        for (mask, flag) in MAPPING {
            if bits & mask != 0 {
                state |= flag;
            }
        }
        Self(state)
    }
}
