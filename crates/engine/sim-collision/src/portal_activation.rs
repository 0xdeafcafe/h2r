//! Visibility portal activation in the current structure.

/// The structure and activation bits can share backing storage. Re-read the
/// block after each portal and update the containing word immediately.
pub trait PortalActivation {
    type Error;

    fn open_activation_set(&mut self) -> Result<(), Self::Error>;
    fn flags(&mut self, portal: u32) -> Result<u8, Self::Error>;
    fn active_word(&mut self, index: u32, mask: u32) -> Result<u32, Self::Error>;
    fn set_active_word(&mut self, index: u32, value: u32) -> Result<(), Self::Error>;
    fn count(&mut self) -> Result<i32, Self::Error>;
}

/// No-way portals cannot transmit visibility in either direction.
pub fn deactivate_no_way_portals<P: PortalActivation>(mut count: i32, set: &mut P) -> Result<(), P::Error> {
    const NO_WAY: u8 = 1 << 3;
    if count <= 0 {
        return Ok(());
    }
    set.open_activation_set()?;
    let mut portal = 0;
    while portal < count {
        let index = portal as u32;
        if set.flags(index)? & NO_WAY != 0 {
            let word = index / 32;
            let mask = 1 << (index % 32);
            let active = set.active_word(word, mask)?;
            set.set_active_word(word, active & !mask)?;
        }
        count = set.count()?;
        portal += 1;
    }
    Ok(())
}
